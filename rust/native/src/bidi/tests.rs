use super::*;

fn fixture(name: &str) -> String {
    let dir = std::env::var_os("FINN_UCD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/usr/share/unicode".into());
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn verify(text: &str, mode: u8, expected: Option<u8>, levels: &str, visual: &str) {
    let mut chars: Vec<_> = text.chars().map(Char::new).collect();
    let base = resolve(&mut chars, (mode != 2).then_some(mode));
    if let Some(expected) = expected {
        assert_eq!(base, expected, "{text:?}, mode {mode}");
    }
    let mut order = Vec::new();
    let mut checks = levels.split_ascii_whitespace();
    for (i, value) in chars.iter().enumerate() {
        let check = checks.next().unwrap();
        if value.source.removed() {
            assert_eq!(check, "x");
        } else {
            assert_eq!(
                value.level,
                check.parse::<u8>().unwrap(),
                "text {text:?} mode {mode} at {i}, expected {levels}, got {chars:?}"
            );
            order.push(i);
        }
    }
    assert!(checks.next().is_none());
    reorder(&mut order, |&i| chars[i].level);
    assert!(
        order.iter().copied().eq(visual
            .split_ascii_whitespace()
            .map(|s| s.parse::<usize>().unwrap())),
        "order {order:?}, expected {visual}, text {text:?} mode {mode}"
    );
}

#[test]
#[ignore = "requires Unicode 15.1 BidiCharacterTest.txt"]
fn unicode_character_tests() {
    let data = fixture("BidiCharacterTest.txt");
    let mut count = 0;
    for line in data.lines() {
        let raw = line.split('#').next().unwrap().trim();
        if raw.is_empty() {
            continue;
        }
        let fields: Vec<_> = raw.split(';').collect();
        let text: String = fields[0]
            .split_ascii_whitespace()
            .map(|s| char::from_u32(u32::from_str_radix(s, 16).unwrap()).unwrap())
            .collect();
        verify(
            &text,
            fields[1].parse().unwrap(),
            Some(fields[2].parse().unwrap()),
            fields[3],
            fields[4],
        );
        count += 1;
    }
    println!("Checked {count} character cases");
    assert_eq!(count, 91707);
}

#[test]
#[ignore = "requires Unicode 15.1 BidiTest.txt"]
fn unicode_class_tests() {
    let data = fixture("BidiTest.txt");
    let (mut levels, mut visual) = ("", "");
    let mut count = 0;
    for line in data.lines() {
        let raw = line.split('#').next().unwrap().trim();
        if raw.is_empty() {
            continue;
        }
        if let Some(value) = raw.strip_prefix("@Levels:") {
            levels = value;
            continue;
        }
        if let Some(value) = raw.strip_prefix("@Reorder:") {
            visual = value;
            continue;
        }
        if raw.starts_with('@') {
            continue;
        }
        let (input, flags) = raw.split_once(';').unwrap();
        let text: String = input
            .split_ascii_whitespace()
            .map(|class| match class {
                "L" => 'A',
                "R" => 'א',
                "AL" => 'ع',
                "EN" => '1',
                "AN" => '١',
                "ES" => '+',
                "ET" => '$',
                "CS" => ',',
                "NSM" => '\u{301}',
                "BN" => '\u{ad}',
                "B" => '\n',
                "S" => '\t',
                "WS" => ' ',
                "ON" => '!',
                "LRE" => '\u{202a}',
                "RLE" => '\u{202b}',
                "PDF" => '\u{202c}',
                "LRO" => '\u{202d}',
                "RLO" => '\u{202e}',
                "LRI" => '\u{2066}',
                "RLI" => '\u{2067}',
                "FSI" => '\u{2068}',
                "PDI" => '\u{2069}',
                _ => panic!("unknown class {class}"),
            })
            .collect();
        let flags = u8::from_str_radix(flags.trim(), 16).unwrap();
        for (bit, mode) in [(1, 2), (2, 0), (4, 1)] {
            if flags & bit != 0 {
                verify(&text, mode, None, levels, visual);
                count += 1;
            }
        }
    }
    println!("Checked {count} class cases");
    assert_eq!(count, 770241);
}

fn spans(text: &str) -> Vec<(&str, u8)> {
    let layout = layout(text).unwrap();
    let boundaries: Vec<_> = crate::grapheme::boundaries(text).collect();
    let mut covered = vec![false; text.len()];
    for span in &layout.spans {
        assert!(boundaries.contains(&span.bytes.start));
        assert!(boundaries.contains(&span.bytes.end));
        for byte in &mut covered[span.bytes.clone()] {
            assert!(!*byte);
            *byte = true;
        }
    }
    assert!(covered.into_iter().all(|b| b));
    layout
        .spans
        .into_iter()
        .map(|span| (&text[span.bytes], span.level))
        .collect()
}

#[test]
fn common_labels_need_no_extra_runs() {
    for text in [
        "",
        "Ethernet (en0)",
        "Ağ ayarları",
        "音声 💻 🇩🇪",
        "e\u{301}",
    ] {
        assert!(layout(text).is_none());
    }
}

#[test]
fn shape_whole_clusters_in_visual_order() {
    assert_eq!(
        spans("Wi-Fi אבּג (5G)"),
        [("Wi-Fi ", 0), ("אבּג", 1), (" (", 0), ("5", 2), ("G)", 0)]
    );
    assert_eq!(spans("شبكة 123"), [("123", 2), ("شبكة ", 1)]);
    assert_eq!(spans("אב (ab) ג"), [(") ג", 1), ("ab", 2), ("אב (", 1)]);
    assert_eq!(spans("אב\nCD"), [("אב\n", 1), ("CD", 0)]);
    assert!(layout("مرحبا ١٢٣ ABC").unwrap().rtl);
    assert!(!layout("A مرحبا").unwrap().rtl);
    spans("شبكة ١٢ 👨🏾‍💻 flag 🇹🇷 1\u{fe0f}\u{20e3}");
}

#[test]
fn nested_isolates_and_directional_controls_stay_in_their_paragraph() {
    assert_eq!(
        spans("x\u{2067}אב12\u{2069}y"),
        [("x\u{2067}", 0), ("12", 2), ("אב", 1), ("\u{2069}y", 0)]
    );
    assert_eq!(
        spans("x\u{202e}abc\u{202c}y"),
        [("x\u{202e}", 0), ("abc\u{202c}", 1), ("y", 0)]
    );
    for control in ['\u{2068}', '\u{202b}', '\u{202e}'] {
        let s = format!(
            "{}א(1)\n{}",
            control.to_string().repeat(256),
            "\u{2069}".repeat(256)
        );
        spans(&s);
    }
}
