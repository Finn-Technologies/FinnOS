//! Open-book Reader Mode rendering for text, Markdown, HTML and EPUB.
//!
//! Text is paginated into two facing pages and drawn with Cairo so the stage
//! keeps the warm paper, cover board, stacked edges and curved gutter from
//! the Viewer.pen Reader Mode frame without depending on a rich-text widget.

use gtk::cairo;

pub struct BookStyle {
    pub font_size: f64,
    pub margin_ratio: f64,
    pub paper: String,
    pub dark_theme: bool,
    pub bottom_left: f64,
    pub bottom_right: f64,
}

pub fn margin_ratio(margins: &str) -> f64 {
    match margins {
        "narrow" => 0.055,
        "wide" => 0.125,
        _ => 0.088,
    }
}

pub fn book_geometry(w: f64, h: f64) -> (f64, f64, f64, f64) {
    let avail_w = (w - 56.0).max(160.0);
    let avail_h = (h - 146.0).max(180.0);
    let page_w = ((avail_w * 0.5).min(avail_h * 0.70)).max(70.0);
    let height = (page_w / 0.70).min(avail_h);
    let book_w = page_w * 2.0;
    let x = (w - book_w) * 0.5;
    let y = (h - 84.0 - height) * 0.5;
    (x, y, page_w, height)
}

fn temp_context() -> Option<(cairo::ImageSurface, cairo::Context)> {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 4, 4).ok()?;
    let context = cairo::Context::new(&surface).ok()?;
    Some((surface, context))
}

fn measure_text(cr: &cairo::Context, text: &str, font_size: f64) -> f64 {
    let measured = cr
        .text_extents(text)
        .map(|extents| extents.width())
        .unwrap_or(0.0);
    if measured.is_finite() && measured > 0.1 {
        measured
    } else {
        text.chars().count() as f64 * font_size * 0.56
    }
}

fn wrap_text(cr: &cairo::Context, text: &str, width: f64, font_size: f64) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.replace('\r', "").split('\n') {
        let paragraph = paragraph.trim_end();
        if paragraph.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            let measured = measure_text(cr, &candidate, font_size);
            if measured > width && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current = word.to_string();
            } else if measured > width && current.is_empty() {
                let mut piece = String::new();
                for ch in word.chars() {
                    piece.push(ch);
                    let width_piece = measure_text(cr, &piece, font_size);
                    if width_piece > width && piece.chars().count() > 1 {
                        piece.pop();
                        lines.push(std::mem::take(&mut piece));
                        piece.push(ch);
                    }
                }
                current = piece;
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

pub fn build_pages(
    text: &str,
    font_size: f64,
    page_w: f64,
    page_h: f64,
    margin_ratio: f64,
) -> Vec<Vec<String>> {
    let inner_w = (page_w * (1.0 - margin_ratio * 2.0)).max(120.0);
    let inner_h = (page_h - 92.0).max(100.0);
    let line_height = (font_size * 1.58).max(14.0);
    let max_lines = ((inner_h / line_height).floor() as usize).max(4);
    let Some((_surface, cr)) = temp_context() else {
        return vec![vec![text.to_string()]];
    };
    cr.select_font_face(
        "Sans",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size(font_size);
    let mut lines = wrap_text(&cr, text, inner_w, font_size);
    while lines.last().map(|line| line.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    let mut pages = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let end = (index + max_lines).min(lines.len());
        pages.push(lines[index..end].to_vec());
        index = end;
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

fn set_color(cr: &cairo::Context, r: u8, g: u8, b: u8, alpha: f64) {
    cr.set_source_rgba(
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
        alpha,
    );
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let radius = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - radius, y + radius, radius, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - radius, y + h - radius, radius, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(x + radius, y + h - radius, radius, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + radius, y + radius, radius, std::f64::consts::PI, std::f64::consts::PI * 1.5);
    cr.close_path();
}

fn paper_colors(style: &BookStyle) -> ((u8, u8, u8), (u8, u8, u8), (u8, u8, u8)) {
    match style.paper.as_str() {
        "sepia" => ((242, 232, 213), (58, 46, 34), (128, 108, 86)),
        "dark" => ((24, 27, 35), (230, 235, 242), (132, 140, 154)),
        "light" => ((252, 249, 242), (38, 36, 34), (130, 116, 100)),
        _ if style.dark_theme => ((28, 31, 40), (230, 235, 242), (136, 144, 158)),
        _ => ((250, 247, 239), (40, 37, 33), (126, 110, 92)),
    }
}

pub type ReaderPos = (usize, usize);

fn pos_le(a: ReaderPos, b: ReaderPos) -> bool {
    a.0 < b.0 || (a.0 == b.0 && a.1 <= b.1)
}

pub fn hit_test(
    w: f64,
    h: f64,
    style: &BookStyle,
    pages: &[Vec<String>],
    display_page: usize,
    x: f64,
    y: f64,
) -> Option<ReaderPos> {
    let (px, py, pw, ph) = book_geometry(w, h);
    let (page, page_x) = if x >= px && x < px + pw {
        (display_page, px)
    } else if x >= px + pw && x < px + pw * 2.0 {
        (display_page + 1, px + pw)
    } else {
        return None;
    };
    if y < py || y > py + ph {
        return None;
    }
    let lines = pages.get(page)?;
    if lines.is_empty() {
        return Some((page, 0));
    }
    let margin = pw * style.margin_ratio;
    let inner_w = (pw - margin * 2.0).max(80.0);
    if x < page_x + margin - 8.0 || x > page_x + pw - margin + 8.0 {
        return None;
    }
    let line_height = (style.font_size * 1.58).max(14.0);
    let mut cursor = py + 58.0 + style.font_size;
    for (index, line) in lines.iter().enumerate() {
        let first_heading = page == 0 && index == 0 && !line.is_empty() && line.chars().count() <= 64;
        let advance = if line.is_empty() {
            line_height * 0.62
        } else if first_heading {
            let heading_size = (style.font_size * 1.55).clamp(21.0, 34.0);
            line_height + heading_size * 0.55
        } else {
            line_height
        };
        if y <= cursor + advance || index + 1 == lines.len() {
            return Some((page, index));
        }
        cursor += advance;
    }
    Some((page, lines.len().saturating_sub(1)))
}

pub fn selection_text(pages: &[Vec<String>], start: ReaderPos, end: ReaderPos) -> String {
    let (start, end) = if pos_le(start, end) { (start, end) } else { (end, start) };
    let mut out = Vec::new();
    for page_index in start.0..=end.0.min(pages.len().saturating_sub(1)) {
        let Some(lines) = pages.get(page_index) else { continue };
        let first = if page_index == start.0 { start.1 } else { 0 };
        let last = if page_index == end.0 { end.1 } else { lines.len().saturating_sub(1) };
        for line in lines.iter().take(last + 1).skip(first) {
            if !line.trim().is_empty() {
                out.push(line.trim().to_string());
            }
        }
    }
    out.join(" ")
}

fn line_selected(page: usize, line: usize, selection: Option<(ReaderPos, ReaderPos)>) -> bool {
    let Some((a, b)) = selection else { return false };
    let pos = (page, line);
    let (start, end) = if pos_le(a, b) { (a, b) } else { (b, a) };
    pos_le(start, pos) && pos_le(pos, end)
}

fn draw_page_text(
    cr: &cairo::Context,
    page_x: f64,
    page_y: f64,
    page_w: f64,
    page_h: f64,
    lines: &[String],
    title: &str,
    folio: usize,
    style: &BookStyle,
    paper_text: (u8, u8, u8),
    paper_muted: (u8, u8, u8),
    first_page: bool,
    page_index: usize,
    selection: Option<(ReaderPos, ReaderPos)>,
) {
    let margin = page_w * style.margin_ratio;
    let inner_w = (page_w - margin * 2.0).max(80.0);
    cr.save().ok();
    cr.rectangle(page_x, page_y, page_w, page_h);
    cr.clip();

    // Running head
    cr.select_font_face(
        "Fixel Display",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Bold,
    );
    cr.set_font_size(9.5);
    let running = title.trim().to_uppercase();
    if !running.is_empty() {
        let mut label = running;
        while cr.text_extents(&label).map(|e| e.width()).unwrap_or(0.0) > inner_w
            && label.chars().count() > 4
        {
            label.pop();
        }
        if let Ok(extents) = cr.text_extents(&label) {
            set_color(cr, paper_muted.0, paper_muted.1, paper_muted.2, 0.85);
            let x = page_x + (page_w - extents.width()) * 0.5 - extents.x_bearing();
            let _ = cr.move_to(x, page_y + 30.0);
            let _ = cr.show_text(&label);
        }
    }

    let line_height = (style.font_size * 1.58).max(14.0);
    let mut y = page_y + 58.0 + style.font_size;
    cr.select_font_face(
        "Fixel Display",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size(style.font_size);
    let mut first = first_page;
    for (line_index, line) in lines.iter().enumerate() {
        if line.is_empty() {
            y += line_height * 0.62;
            continue;
        }
        if line_selected(page_index, line_index, selection) {
            cr.set_source_rgba(0.0, 123.0 / 255.0, 1.0, 0.24);
            cr.rectangle(page_x + margin - 4.0, y - style.font_size * 0.92, inner_w + 8.0, line_height * 1.12);
            let _ = cr.fill();
        }
        if first && line.chars().count() <= 64 {
            cr.select_font_face(
                "Fixel Display",
                cairo::FontSlant::Normal,
                cairo::FontWeight::Bold,
            );
            let mut heading_size = (style.font_size * 1.55).clamp(21.0, 34.0);
            let mut measured = inner_w + 1.0;
            while measured > inner_w && heading_size > style.font_size * 1.05 {
                cr.set_font_size(heading_size);
                measured = cr.text_extents(line).map(|e| e.width()).unwrap_or(0.0);
                if measured > inner_w {
                    heading_size *= (inner_w / measured).clamp(0.78, 0.96);
                }
            }
            cr.set_font_size(heading_size);
            set_color(cr, paper_text.0, paper_text.1, paper_text.2, 1.0);
            let _ = cr.move_to(page_x + margin, y + heading_size * 0.25);
            let _ = cr.show_text(line);
            cr.set_source_rgb(0.0, 123.0 / 255.0, 1.0);
            let heading_width = cr
                .text_extents(line)
                .map(|extents| extents.width().min(inner_w * 0.42))
                .unwrap_or(64.0)
                .max(42.0);
            cr.rectangle(page_x + margin, y + heading_size * 0.42, heading_width, 2.0);
            let _ = cr.fill();
            cr.select_font_face(
                "Fixel Display",
                cairo::FontSlant::Normal,
                cairo::FontWeight::Normal,
            );
            cr.set_font_size(style.font_size);
            y += line_height + heading_size * 0.55;
            first = false;
            continue;
        }
        cr.select_font_face(
            "Fixel Display",
            cairo::FontSlant::Normal,
            cairo::FontWeight::Normal,
        );
        cr.set_font_size(style.font_size);
        set_color(cr, paper_text.0, paper_text.1, paper_text.2, 0.96);
        let _ = cr.move_to(page_x + margin, y);
        let _ = cr.show_text(line);
        y += line_height;
        first = false;
        if y > page_y + page_h - 34.0 {
            break;
        }
    }

    // Folio
    cr.select_font_face(
        "Fixel Display",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Bold,
    );
    cr.set_font_size(11.0);
    let number = folio.to_string();
    if let Ok(extents) = cr.text_extents(&number) {
        set_color(cr, paper_text.0, paper_text.1, paper_text.2, 0.72);
        let x = page_x + (page_w - extents.width()) * 0.5 - extents.x_bearing();
        let _ = cr.move_to(x, page_y + page_h - 22.0);
        let _ = cr.show_text(&number);
    }
    cr.restore().ok();
}

pub fn draw_book(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    pages: &[Vec<String>],
    title: &str,
    page_index: usize,
    style: &BookStyle,
    selection: Option<(ReaderPos, ReaderPos)>,
) {
    // Stage backdrop, with the window's bottom corner radius so the window
    // keeps identical rounded corners whether side panels are open or not.
    cr.save().ok();
    let bl = style.bottom_left.clamp(0.0, w * 0.5).min(h * 0.5);
    let br = style.bottom_right.clamp(0.0, w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(w, 0.0);
    if br > 0.0 {
        cr.arc(w - br, h - br, br, 0.0, std::f64::consts::FRAC_PI_2);
    } else {
        cr.line_to(w, h);
    }
    if bl > 0.0 {
        cr.arc(bl, h - bl, bl, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    } else {
        cr.line_to(0.0, h);
    }
    cr.close_path();
    cr.clip();
    if style.dark_theme {
        let gradient = cairo::LinearGradient::new(0.0, 0.0, 0.0, h);
        gradient.add_color_stop_rgb(0.0, 17.0 / 255.0, 19.0 / 255.0, 25.0 / 255.0);
        gradient.add_color_stop_rgb(1.0, 13.0 / 255.0, 15.0 / 255.0, 20.0 / 255.0);
        let _ = cr.set_source(&gradient);
    } else {
        let gradient = cairo::LinearGradient::new(0.0, 0.0, 0.0, h);
        gradient.add_color_stop_rgb(0.0, 245.0 / 255.0, 246.0 / 255.0, 249.0 / 255.0);
        gradient.add_color_stop_rgb(1.0, 234.0 / 255.0, 236.0 / 255.0, 241.0 / 255.0);
        let _ = cr.set_source(&gradient);
    }
    let _ = cr.paint();
    cr.restore().ok();

    let (px, py, pw, ph) = book_geometry(w, h);
    let book_w = pw * 2.0;
    let (paper, paper_text, paper_muted) = paper_colors(style);

    // Soft shadow under the book
    for index in (0..5).rev() {
        let spread = index as f64 * 3.0;
        let alpha = if style.dark_theme { 0.20 } else { 0.07 };
        set_color(cr, 0, 0, 0, alpha * (1.0 - index as f64 / 5.0));
        rounded_rect(cr, px - 12.0 - spread, py - 8.0 + spread * 0.6, book_w + 24.0 + spread * 2.0, ph + 16.0 + spread, 14.0 + spread);
        let _ = cr.fill();
    }

    // Dark cloth cover and stacked fore-edge
    set_color(cr, 28, 30, 36, 1.0);
    rounded_rect(cr, px - 12.0, py - 9.0, book_w + 24.0, ph + 18.0, 10.0);
    let _ = cr.fill();
    for index in (0..=3).rev() {
        let offset = index as f64 * 2.0;
        set_color(cr, 226, 220, 207, 0.95);
        rounded_rect(cr, px - 5.0 + offset, py + offset * 0.4, book_w + 10.0, ph + 2.0, 3.0);
        let _ = cr.fill();
    }

    // Pages
    cr.save().ok();
    rounded_rect(cr, px, py, book_w, ph, 5.0);
    cr.clip();
    set_color(cr, paper.0, paper.1, paper.2, 1.0);
    cr.rectangle(px, py, book_w, ph);
    let _ = cr.fill();

    let left_lines = pages.get(page_index).cloned().unwrap_or_default();
    let right_lines = pages.get(page_index + 1).cloned().unwrap_or_default();
    let has_right = page_index + 1 < pages.len();

    draw_page_text(
        cr,
        px,
        py,
        pw,
        ph,
        &left_lines,
        title,
        page_index + 1,
        style,
        paper_text,
        paper_muted,
        page_index == 0,
        page_index,
        selection,
    );
    if has_right {
        draw_page_text(
            cr,
            px + pw,
            py,
            pw,
            ph,
            &right_lines,
            title,
            page_index + 2,
            style,
            paper_text,
            paper_muted,
            false,
            page_index + 1,
            selection,
        );
    }

    // Gutter shading and center crease
    let center = px + pw;
    let shade_left = cairo::LinearGradient::new(center - 46.0, 0.0, center, 0.0);
    shade_left.add_color_stop_rgba(0.0, 70.0 / 255.0, 55.0 / 255.0, 40.0 / 255.0, 0.0);
    shade_left.add_color_stop_rgba(1.0, 70.0 / 255.0, 55.0 / 255.0, 40.0 / 255.0, 0.20);
    let _ = cr.set_source(&shade_left);
    cr.rectangle(center - 46.0, py, 46.0, ph);
    let _ = cr.fill();
    let shade_right = cairo::LinearGradient::new(center, 0.0, center + 46.0, 0.0);
    shade_right.add_color_stop_rgba(0.0, 70.0 / 255.0, 55.0 / 255.0, 40.0 / 255.0, 0.20);
    shade_right.add_color_stop_rgba(1.0, 70.0 / 255.0, 55.0 / 255.0, 40.0 / 255.0, 0.0);
    let _ = cr.set_source(&shade_right);
    cr.rectangle(center, py, 46.0, ph);
    let _ = cr.fill();
    set_color(cr, 40, 33, 26, 0.30);
    cr.rectangle(center - 0.6, py, 1.2, ph);
    let _ = cr.fill();
    cr.restore().ok();

    // Page rim highlight
    set_color(cr, 255, 255, 255, 0.18);
    cr.set_line_width(1.0);
    rounded_rect(cr, px + 0.5, py + 0.5, book_w - 1.0, ph - 1.0, 5.0);
    let _ = cr.stroke();
    set_color(cr, 0, 0, 0, if style.dark_theme { 0.28 } else { 0.10 });
    cr.rectangle(px, py + ph - 2.0, book_w, 2.0);
    let _ = cr.fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_pages_split_and_keep_text() {
        let text = format!("Chapter one\n\n{}", "The quiet coast stayed open all evening. ".repeat(80));
        let (_, _, page_w, page_h) = book_geometry(1120.0, 800.0);
        let pages = build_pages(&text, 15.0, page_w, page_h, margin_ratio("regular"));
        assert!(pages.len() > 2);
        assert!(pages.iter().all(|page| !page.is_empty()));
        let joined: String = pages.iter().flatten().cloned().collect::<Vec<_>>().join(" ");
        assert!(joined.contains("quiet coast"));
    }
}

pub fn draw_book_transition(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    pages: &[Vec<String>],
    title: &str,
    from_page: usize,
    to_page: usize,
    progress: f64,
    style: &BookStyle,
    selection: Option<(ReaderPos, ReaderPos)>,
) {
    let t = progress.clamp(0.0, 1.0);
    let left = pages.get(from_page).cloned().unwrap_or_default();
    let right = pages.get(to_page + 1).cloned().unwrap_or_default();
    let base = vec![left, right];
    draw_book(cr, w, h, &base, title, 0, style, selection);
    if t <= 0.0 || t >= 1.0 {
        return;
    }
    let (px, py, pw, ph) = book_geometry(w, h);
    let center = px + pw;
    let angle = t * std::f64::consts::PI;
    let cos = angle.cos();
    let (paper, paper_text, paper_muted) = paper_colors(style);
    let (leaf, leaf_x, leaf_w, folio, first_page) = if t <= 0.5 {
        let width = (pw * cos.max(0.0)).max(0.0);
        (
            pages.get(from_page + 1).cloned().unwrap_or_default(),
            center,
            width,
            from_page + 2,
            false,
        )
    } else {
        let width = (pw * (-cos).max(0.0)).max(0.0);
        (
            pages.get(to_page).cloned().unwrap_or_default(),
            center - width,
            width,
            to_page + 1,
            to_page == 0,
        )
    };
    if leaf_w <= 1.0 {
        return;
    }
    cr.save().ok();
    cr.rectangle(leaf_x, py, leaf_w, ph);
    cr.clip();
    cr.translate(leaf_x, py);
    cr.scale(leaf_w / pw, 1.0);
    set_color(cr, paper.0, paper.1, paper.2, 1.0);
    cr.rectangle(0.0, 0.0, pw, ph);
    let _ = cr.fill();
    draw_page_text(
        cr,
        0.0,
        0.0,
        pw,
        ph,
        &leaf,
        title,
        folio,
        style,
        paper_text,
        paper_muted,
        first_page,
        if t <= 0.5 { from_page + 1 } else { to_page },
        selection,
    );
    cr.restore().ok();

    // Curved page shading across the turning leaf and a soft shadow at the spine.
    let shade = if t <= 0.5 {
        cairo::LinearGradient::new(center, 0.0, center + leaf_w, 0.0)
    } else {
        cairo::LinearGradient::new(leaf_x, 0.0, center, 0.0)
    };
    let dark = if style.dark_theme { 0.34 } else { 0.20 };
    let peak = (angle.sin().abs()).clamp(0.0, 1.0);
    if t <= 0.5 {
        shade.add_color_stop_rgba(0.0, 0.05, 0.04, 0.03, dark * peak);
        shade.add_color_stop_rgba(0.55, 0.05, 0.04, 0.03, dark * 0.25 * peak);
        shade.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.10 * peak);
    } else {
        shade.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.10 * peak);
        shade.add_color_stop_rgba(0.45, 0.05, 0.04, 0.03, dark * 0.25 * peak);
        shade.add_color_stop_rgba(1.0, 0.05, 0.04, 0.03, dark * peak);
    }
    let _ = cr.set_source(&shade);
    cr.rectangle(leaf_x, py, leaf_w, ph);
    let _ = cr.fill();
    set_color(cr, 30, 28, 25, 0.28 * peak);
    let edge_x = if t <= 0.5 { leaf_x + leaf_w } else { leaf_x };
    cr.rectangle(edge_x - 0.6, py, 1.2, ph);
    let _ = cr.fill();
    // Spine crease stays visible above the leaf.
    set_color(cr, 40, 33, 26, 0.30);
    cr.rectangle(center - 0.6, py, 1.2, ph);
    let _ = cr.fill();
}
