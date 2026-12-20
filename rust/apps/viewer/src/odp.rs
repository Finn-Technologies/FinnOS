//! Minimal OpenDocument Presentation (.odp / .fodp) display fallback.
//!
//! The CraftLibs display allowlist has no ODP importer, so the viewer reads the
//! ODF XML itself and renders readable slide cards with Cairo. Text, headings,
//! lists and slide order are preserved; pictures and animations are not.

use gtk::cairo;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs;
use std::io::Read;
use std::path::Path;

pub struct OdpDeck {
    pub slides: Vec<Vec<String>>,
    pub aspect: f64,
}

fn local_name(name: &[u8]) -> String {
    let text = String::from_utf8_lossy(name);
    text.rsplit(':').next().unwrap_or("").to_string()
}

fn attr_value(event: &quick_xml::events::BytesStart, wanted: &str) -> Option<String> {
    for attr in event.attributes().flatten() {
        let key = local_name(attr.key.as_ref());
        if key == wanted {
            return String::from_utf8(attr.value.to_vec()).ok();
        }
    }
    None
}

fn parse_length(value: &str) -> Option<f64> {
    let lower = value.trim().to_lowercase();
    for (suffix, factor) in [
        ("cm", 1.0),
        ("mm", 0.1),
        ("in", 2.54),
        ("pt", 2.54 / 72.0),
        ("pc", 2.54 / 6.0),
    ] {
        if let Some(number) = lower.strip_suffix(suffix) {
            if let Ok(v) = number.trim().parse::<f64>() {
                return Some(v * factor);
            }
        }
    }
    value.trim().parse::<f64>().ok()
}

pub fn load(path: &Path) -> Result<OdpDeck, String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let xml = if extension == "fodp" {
        fs::read_to_string(path).map_err(|e| format!("This presentation cannot be read: {e}"))?
    } else {
        let file = fs::File::open(path).map_err(|e| format!("This presentation cannot be read: {e}"))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("This presentation cannot be read: {e}"))?;
        let mut content = String::new();
        archive
            .by_name("content.xml")
            .map_err(|_| "This presentation has no content.xml.".to_string())?
            .read_to_string(&mut content)
            .map_err(|e| format!("This presentation cannot be read: {e}"))?;
        content
    };
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);
    let mut slides: Vec<Vec<String>> = Vec::new();
    let mut in_page = false;
    let mut in_paragraph = false;
    let mut paragraph = String::new();
    let mut frame_class = String::new();
    let mut page_width = 0.0_f64;
    let mut page_height = 0.0_f64;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "page-layout-properties" {
                    if let Some(w) = attr_value(&event, "page-width").as_deref().and_then(parse_length) {
                        page_width = w;
                    }
                    if let Some(h) = attr_value(&event, "page-height").as_deref().and_then(parse_length) {
                        page_height = h;
                    }
                } else if name == "frame" || name == "custom-shape" || name == "rect" {
                    frame_class = attr_value(&event, "class").unwrap_or_default();
                } else if name == "page" {
                    in_page = true;
                    slides.push(Vec::new());
                } else if in_page && (name == "p" || name == "h") {
                    in_paragraph = true;
                    paragraph.clear();
                }
            }
            Ok(Event::Empty(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "page-layout-properties" {
                    if let Some(w) = attr_value(&event, "page-width").as_deref().and_then(parse_length) {
                        page_width = w;
                    }
                    if let Some(h) = attr_value(&event, "page-height").as_deref().and_then(parse_length) {
                        page_height = h;
                    }
                }
            }
            Ok(Event::Text(event)) => {
                if in_paragraph {
                    if let Ok(text) = event.decode() {
                        if let Ok(unescaped) = quick_xml::escape::unescape(&text) {
                            paragraph.push_str(&unescaped);
                        }
                    }
                }
            }
            Ok(Event::End(event)) => {
                let name = local_name(event.name().as_ref());
                if (name == "p" || name == "h") && in_paragraph {
                    in_paragraph = false;
                    let text = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        if let Some(slide) = slides.last_mut() {
                            if frame_class == "title" {
                                slide.insert(0, format!("@TITLE@{}", text));
                            } else {
                                slide.push(text);
                            }
                        }
                    }
                    frame_class.clear();
                    paragraph.clear();
                } else if name == "page" {
                    in_page = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    slides.retain(|slide| !slide.is_empty());
    if slides.is_empty() {
        return Err("This presentation has no readable slides.".into());
    }
    let aspect = if page_width > 0.0 && page_height > 0.0 {
        page_width / page_height
    } else {
        16.0 / 9.0
    };
    Ok(OdpDeck { slides, aspect })
}

fn set_color(cr: &cairo::Context, r: u8, g: u8, b: u8, a: f64) {
    cr.set_source_rgba(
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
        a,
    );
}

fn wrap(cr: &cairo::Context, text: &str, width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        let w = cr
            .text_extents(&candidate)
            .map(|e| e.width())
            .unwrap_or(0.0);
        if w > width && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

pub fn render_slides(deck: &OdpDeck) -> Vec<gtk::gdk_pixbuf::Pixbuf> {
    let width = 1280u32;
    let height = ((f64::from(width) / deck.aspect.clamp(1.1, 2.4)).round() as u32).clamp(640, 1000);
    let mut out = Vec::new();
    for (index, slide) in deck.slides.iter().enumerate() {
        let Ok(mut surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, width as i32, height as i32) else {
            continue;
        };
        let Ok(cr) = cairo::Context::new(&surface) else { continue };
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.paint();
        // Thin accent rule at the top, matching the viewer's slide styling.
        set_color(&cr, 0, 123, 255, 1.0);
        cr.rectangle(0.0, 0.0, f64::from(width), 10.0);
        let _ = cr.fill();
        let margin = f64::from(width) * 0.085;
        let mut title: Option<&str> = None;
        let mut body: Vec<&str> = Vec::new();
        for line in slide {
            if let Some(t) = line.strip_prefix("@TITLE@") {
                if title.is_none() {
                    title = Some(t);
                } else {
                    body.push(t);
                }
            } else {
                body.push(line);
            }
        }
        if title.is_none() && !body.is_empty() {
            title = Some(body.remove(0));
        }
        let inner_w = f64::from(width) - margin * 2.0;
        let mut y = margin + 26.0;
        if let Some(title) = title {
            cr.select_font_face("Fixel Display", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(52.0);
            set_color(&cr, 20, 24, 32, 1.0);
            for line in wrap(&cr, title, inner_w) {
                let _ = cr.move_to(margin, y + 48.0);
                let _ = cr.show_text(&line);
                y += 64.0;
            }
            set_color(&cr, 0, 123, 255, 0.85);
            cr.rectangle(margin, y + 2.0, 72.0, 3.0);
            let _ = cr.fill();
            y += 42.0;
        }
        cr.select_font_face("Fixel Display", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(30.0);
        let line_height = 42.0;
        for entry in body {
            set_color(&cr, 15, 20, 28, 1.0);
            cr.arc(margin + 7.0, y - 8.0, 4.0, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            for line in wrap(&cr, entry, inner_w - 30.0) {
                let _ = cr.move_to(margin + 26.0, y);
                let _ = cr.show_text(&line);
                y += line_height;
            }
            y += 12.0;
            if y > f64::from(height) - 70.0 {
                break;
            }
        }
        set_color(&cr, 120, 128, 140, 1.0);
        cr.select_font_face("Fixel Display", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(18.0);
        let footer = format!("{} / {}", index + 1, deck.slides.len());
        let _ = cr.move_to(f64::from(width) - margin - 60.0, f64::from(height) - 28.0);
        let _ = cr.show_text(&footer);
        let _ = index;
        drop(cr);
        surface.flush();
        if let Ok(data) = surface.take_data() {
            let bytes = data.as_ref();
            let mut rgba = Vec::with_capacity(bytes.len());
            for chunk in bytes.chunks_exact(4) {
                rgba.extend_from_slice(&[chunk[2], chunk[1], chunk[0], 255]);
            }
            if let Some(pixbuf) = finn_ui::media::rgba_to_pixbuf(rgba, width, height) {
                out.push(pixbuf);
            }
        }
    }
    out
}
