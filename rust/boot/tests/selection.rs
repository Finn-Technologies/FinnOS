use finn_boot::{select, Entry, System};

#[test]
fn config_and_selection() {
    assert!(Entry::parse("missing.conf", "title Missing").is_none());
    let mut list = [
        Entry::parse("recovery.conf", "linux /vmlinuz\ntitle FinnOS").unwrap(),
        Entry::parse("third.conf", "efi /EFI/Microsoft/boot.efi").unwrap(),
        Entry::parse(
            "FinnOS.conf",
            "Linux /kernel\r\ninitrd /first\ninitrd /second\noptions ro\noptions quiet",
        )
        .unwrap(),
    ];
    let e = select(&mut list, "", None, None).unwrap();
    assert_eq!(e.system(), System::FinnOS);
    assert_eq!(e.options, "ro quiet");
    assert_eq!(e.initrd, ["/first", "/second"]);
    assert_eq!(list[2].system(), System::Recovery);
    let config = "default *.conf\ndefault *CO?ery.CONF";
    assert_eq!(
        select(&mut list, config, None, None).unwrap().system(),
        System::Recovery
    );
    assert_eq!(
        select(&mut list, config, Some("third*"), Some("missing"))
            .unwrap()
            .system(),
        System::Windows
    );
    assert_eq!(
        select(&mut list, config, Some("third*"), Some("finn*"))
            .unwrap()
            .system(),
        System::FinnOS
    );
    assert!(select(&mut [], config, None, None).is_none());
}

#[test]
fn uki_bounds_and_padding() {
    let mut pe = vec![0u8; 256];
    pe[..2].copy_from_slice(b"MZ");
    pe[60] = 64;
    pe[64..66].copy_from_slice(b"PE");
    pe[70] = 2;
    pe[88..94].copy_from_slice(b".osrel");
    pe[104] = 48;
    pe[108] = 192;
    pe[128..136].copy_from_slice(b".cmdline");
    pe[144] = 16;
    pe[148] = 240;
    let os = b"PRETTY_NAME=\"FinnOS Test\"\nID=finnos\n";
    pe[192..192 + os.len()].copy_from_slice(os);
    pe[240..245].copy_from_slice(b"quiet");
    let parse = |data: &[u8]| Entry::uki("boot.efi", "/EFI/Linux/boot.efi", data);
    for len in 0..pe.len() {
        assert!(parse(&pe[..len]).is_none());
    }
    let entry = parse(&pe).unwrap();
    assert_eq!(entry.title, "FinnOS Test");
    assert_eq!(entry.options, "quiet");
    pe[88] = 0;
    assert!(parse(&pe).is_none());
    pe[60..64].fill(255);
    assert!(parse(&pe).is_none());
}
