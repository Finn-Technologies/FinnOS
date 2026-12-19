//! Standalone FinnOS glass system monitor (`finn-monitor`).

mod graph;
mod icons;
mod sampler;

use finn_ui::{
    glass::{rounded_rect_path, GlassCard, GlassRowGroup, GlassSidebar, GlassWindow, WindowControlsPill},
    media, preferences,
};
use graph::SplineGraph;
use gtk::{
    glib, prelude::*, Align, Box, Button, DrawingArea, Entry, EventBox, Label, ListBox,
    Orientation, PolicyType, ScrolledWindow, SelectionMode, Stack,
};
use sampler::{format_bytes, format_kbs, Sampler, Snapshot};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Clone, Copy)]
struct NavItem {
    id: &'static str,
    label: &'static str,
    badge_rgb: (u8, u8, u8),
    svg: &'static [u8],
}

const NAV: &[NavItem] = &[
    NavItem { id: "overview", label: "Overview", badge_rgb: (0x00, 0x66, 0xDB), svg: icons::OVERVIEW },
    NavItem { id: "processes", label: "Processes", badge_rgb: (0x58, 0x56, 0xD6), svg: icons::PROCESSES },
    NavItem { id: "memory", label: "Memory", badge_rgb: (0x16, 0xA3, 0x4A), svg: icons::MEMORY },
    NavItem { id: "io", label: "Storage & Net", badge_rgb: (0xEA, 0x58, 0x0C), svg: icons::NET_DISK },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Pid,
    Cpu,
    Rss,
}

fn caption(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    finn_ui::style(&l, "caption");
    l
}

fn kv_row(key: &str, val: &Label) -> Box {
    let r = Box::new(Orientation::Horizontal, 10);
    r.set_height_request(24);
    let k = Label::new(Some(key));
    k.set_xalign(0.0);
    val.set_xalign(1.0);
    finn_ui::style(val, "caption");
    r.pack_start(&k, false, false, 0);
    r.pack_end(val, true, true, 0);
    r
}

fn metric_card(title: &str, graph: &SplineGraph) -> (GlassCard, Label) {
    let card = GlassCard::with_radius(8.0);
    let inner = Box::new(Orientation::Vertical, 6);
    inner.set_margin_start(12);
    inner.set_margin_end(12);
    inner.set_margin_top(10);
    inner.set_margin_bottom(10);

    let head = Box::new(Orientation::Horizontal, 8);
    let t = caption(title);
    let val = Label::new(Some("—"));
    val.set_xalign(1.0);
    head.pack_start(&t, true, true, 0);
    head.pack_end(&val, false, false, 0);

    inner.pack_start(&head, false, false, 0);
    inner.pack_start(graph.widget(), true, true, 0);
    card.add(&inner);
    (card, val)
}

fn sidebar_row(item: NavItem, selected: Rc<RefCell<&'static str>>) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    let row = Box::new(Orientation::Horizontal, 10);
    row.set_size_request(-1, 34);
    row.set_app_paintable(true);

    let sel_d = selected.clone();
    row.connect_draw(move |w, cr| {
        if *sel_d.borrow() == item.id {
            rounded_rect_path(cr, 0.0, 0.0, f64::from(w.allocated_width()), f64::from(w.allocated_height()), 5.0);
            if preferences::is_dark() {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
            } else {
                cr.set_source_rgba(0x50 as f64 / 255.0, 0x50 as f64 / 255.0, 0x50 as f64 / 255.0, 0x1A as f64 / 255.0);
            }
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&row);

    let badge = DrawingArea::new();
    badge.set_size_request(24, 24);
    badge.set_valign(Align::Center);
    badge.set_margin_start(6);
    badge.connect_draw(move |w, cr| {
        let (r, g, b) = item.badge_rgb;
        cr.arc(12.0, 12.0, 12.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0, 1.0);
        let _ = cr.fill();
        let scale = w.scale_factor().max(1);
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached(item.id, item.svg, 14, 14, scale, (255, 255, 255, 255))
        {
            cr.save().ok();
            cr.translate(5.0, 5.0);
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&badge);

    let lbl = Label::new(Some(item.label));
    lbl.set_xalign(0.0);
    row.pack_start(&badge, false, false, 0);
    row.pack_start(&lbl, true, true, 0);
    eb.add(&row);
    eb
}

fn build_ui(app: &gtk::Application) {
    finn_ui::theme();

    let glass_win = GlassWindow::new("Monitor", 860, 540, 12.0);
    glass_win.set_tint_alpha(0.70);
    glass_win.window().set_application(Some(app));

    let shell = Box::new(Orientation::Horizontal, 0);
    let sidebar = GlassSidebar::new(210);

    let side_hdr = EventBox::new();
    side_hdr.set_visible_window(false);
    let side_title = Label::new(None);
    side_title.set_xalign(0.0);
    side_title.set_margin_start(14);
    side_title.set_margin_top(14);
    side_title.set_margin_bottom(12);
    side_title.set_markup("<span size='large'>Monitor</span>");
    side_hdr.add(&side_title);
    GlassWindow::attach_drag_handle(glass_win.window(), &side_hdr);
    sidebar.add(&side_hdr);

    // Content side.
    let content = Box::new(Orientation::Vertical, 0);
    let hdr_eb = EventBox::new();
    hdr_eb.set_visible_window(false);
    let hdr = Box::new(Orientation::Horizontal, 8);
    hdr.set_margin_start(14);
    hdr.set_margin_end(10);
    hdr.set_margin_top(10);
    hdr.set_margin_bottom(8);
    let page_title = Label::new(None);
    page_title.set_xalign(0.0);
    page_title.set_markup("<span size='large'>Overview</span>");
    let controls = WindowControlsPill::new(glass_win.window());
    hdr.pack_start(&page_title, true, true, 0);
    hdr.pack_end(controls.widget(), false, false, 0);
    hdr_eb.add(&hdr);
    GlassWindow::attach_drag_handle(glass_win.window(), &hdr_eb);

    let stack = Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(finn_ui::motion());
    stack.set_margin_start(12);
    stack.set_margin_end(12);
    stack.set_margin_bottom(12);

    // === Overview Page ===
    let ov_root = Box::new(Orientation::Vertical, 10);
    let grid = gtk::Grid::new();
    grid.set_column_spacing(10);
    grid.set_row_spacing(10);
    grid.set_column_homogeneous(true);
    grid.set_row_homogeneous(true);

    let cpu_g = SplineGraph::new((0.0, 0.45, 0.92), 100.0, false, 140);
    let mem_g = SplineGraph::new((0.12, 0.68, 0.34), 100.0, false, 140);
    let net_g = SplineGraph::new((0.92, 0.40, 0.08), 100.0, true, 140);
    let disk_g = SplineGraph::new((0.46, 0.34, 0.88), 100.0, true, 140);

    let (cpu_c, cpu_val) = metric_card("CPU", &cpu_g);
    let (mem_c, mem_val) = metric_card("Memory", &mem_g);
    let (net_c, net_val) = metric_card("Network", &net_g);
    let (disk_c, disk_val) = metric_card("Disk I/O", &disk_g);

    grid.attach(cpu_c.widget(), 0, 0, 1, 1);
    grid.attach(mem_c.widget(), 1, 0, 1, 1);
    grid.attach(net_c.widget(), 0, 1, 1, 1);
    grid.attach(disk_c.widget(), 1, 1, 1, 1);
    ov_root.pack_start(&grid, true, true, 0);

    let footer_grp = GlassRowGroup::new();
    let load_lbl = Label::new(Some("—"));
    let uptime_lbl = Label::new(Some("—"));
    footer_grp.add_row(&kv_row("Load average", &load_lbl));
    footer_grp.add_row(&kv_row("Uptime", &uptime_lbl));
    ov_root.pack_start(footer_grp.widget(), false, false, 0);

    // === Processes Page ===
    let proc_root = Box::new(Orientation::Vertical, 8);
    let proc_bar = Box::new(Orientation::Horizontal, 8);
    let proc_search = Entry::new();
    proc_search.set_placeholder_text(Some("Filter processes…"));
    proc_search.set_hexpand(true);
    let end_btn = Button::with_label("End Process");
    end_btn.set_sensitive(false);
    finn_ui::style(&end_btn, "destructive-action");
    proc_bar.pack_start(&proc_search, true, true, 0);
    proc_bar.pack_end(&end_btn, false, false, 0);

    let confirm_bar = Box::new(Orientation::Horizontal, 8);
    confirm_bar.set_no_show_all(true);
    let confirm_lbl = Label::new(None);
    confirm_lbl.set_xalign(0.0);
    let confirm_yes = Button::with_label("Send SIGTERM");
    finn_ui::style(&confirm_yes, "destructive-action");
    let confirm_no = Button::with_label("Cancel");
    confirm_bar.pack_start(&confirm_lbl, true, true, 0);
    confirm_bar.pack_end(&confirm_no, false, false, 0);
    confirm_bar.pack_end(&confirm_yes, false, false, 0);

    let sort_bar = Box::new(Orientation::Horizontal, 6);
    let sort_name = Button::with_label("Name");
    let sort_pid = Button::with_label("PID");
    let sort_cpu = Button::with_label("CPU %");
    let sort_rss = Button::with_label("Memory");
    for b in [&sort_name, &sort_pid, &sort_cpu, &sort_rss] {
        b.set_relief(gtk::ReliefStyle::None);
    }
    sort_bar.pack_start(&sort_name, true, true, 0);
    sort_bar.pack_start(&sort_pid, false, false, 0);
    sort_bar.pack_start(&sort_cpu, false, false, 0);
    sort_bar.pack_end(&sort_rss, false, false, 0);

    let proc_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    proc_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    proc_scroll.set_shadow_type(gtk::ShadowType::None);
    let proc_list = ListBox::new();
    proc_list.set_selection_mode(SelectionMode::None);
    proc_scroll.add(&proc_list);

    let proc_status = caption("");
    proc_root.pack_start(&proc_bar, false, false, 0);
    proc_root.pack_start(&confirm_bar, false, false, 0);
    proc_root.pack_start(&sort_bar, false, false, 0);
    proc_root.pack_start(&proc_scroll, true, true, 0);
    proc_root.pack_end(&proc_status, false, false, 0);

    // === Memory Page ===
    let mem_root = Box::new(Orientation::Vertical, 10);
    let mem_big_g = SplineGraph::new((0.12, 0.68, 0.34), 100.0, false, 160);
    let swap_g = SplineGraph::new((0.58, 0.42, 0.90), 100.0, false, 100);
    let (mem_big_c, mem_big_val) = metric_card("RAM Utilization", &mem_big_g);
    let (swap_c, swap_val) = metric_card("Swap Utilization", &swap_g);
    mem_root.pack_start(mem_big_c.widget(), true, true, 0);
    mem_root.pack_start(swap_c.widget(), false, false, 0);

    let mem_grp = GlassRowGroup::new();
    let m_total = Label::new(Some("—"));
    let m_used = Label::new(Some("—"));
    let m_avail = Label::new(Some("—"));
    let m_free = Label::new(Some("—"));
    let m_swap = Label::new(Some("—"));
    mem_grp.add_row(&kv_row("Total RAM", &m_total));
    mem_grp.add_row(&kv_row("Used", &m_used));
    mem_grp.add_row(&kv_row("Available", &m_avail));
    mem_grp.add_row(&kv_row("Free", &m_free));
    mem_grp.add_row(&kv_row("Swap used / total", &m_swap));
    mem_root.pack_start(mem_grp.widget(), false, false, 0);

    // === Storage & Net Page ===
    let io_root = Box::new(Orientation::Vertical, 10);
    let io_net_g = SplineGraph::new((0.92, 0.40, 0.08), 100.0, true, 120);
    let io_disk_g = SplineGraph::new((0.46, 0.34, 0.88), 100.0, true, 120);
    let (io_net_c, io_net_val) = metric_card("Network Throughput", &io_net_g);
    let (io_disk_c, io_disk_val) = metric_card("Disk Throughput", &io_disk_g);
    io_root.pack_start(io_net_c.widget(), false, false, 0);
    io_root.pack_start(io_disk_c.widget(), false, false, 0);

    let iface_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    iface_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    let iface_grp_holder = Box::new(Orientation::Vertical, 0);
    iface_scroll.add(&iface_grp_holder);
    io_root.pack_start(&iface_scroll, true, true, 0);

    stack.add_named(&ov_root, "overview");
    stack.add_named(&proc_root, "processes");
    stack.add_named(&mem_root, "memory");
    stack.add_named(&io_root, "io");
    stack.set_visible_child_name("overview");

    // Sidebar wiring.
    let selected_nav = Rc::new(RefCell::new("overview"));
    let nav_rows: Rc<RefCell<Vec<Box>>> = Rc::new(RefCell::new(Vec::new()));
    for &item in NAV {
        let eb = sidebar_row(item, selected_nav.clone());
        eb.set_margin_start(10);
        eb.set_margin_end(10);
        eb.set_margin_bottom(3);
        if let Some(child) = eb.child().and_then(|c| c.downcast::<Box>().ok()) {
            nav_rows.borrow_mut().push(child);
        }
        let sel = selected_nav.clone();
        let st = stack.clone();
        let ttl = page_title.clone();
        let all = nav_rows.clone();
        eb.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                *sel.borrow_mut() = item.id;
                st.set_visible_child_name(item.id);
                ttl.set_markup(&format!("<span size='large'>{}</span>", item.label));
                for r in all.borrow().iter() {
                    r.queue_draw();
                }
            }
            glib::Propagation::Stop
        });
        sidebar.add(&eb);
    }

    // Shared sampler & process UI state.
    let sampler = Rc::new(RefCell::new(Sampler::new()));
    let latest_snap = Rc::new(RefCell::new(Snapshot::default()));
    let selected_pid = Rc::new(RefCell::new(None::<(i32, String)>));
    let sort_col = Rc::new(RefCell::new(SortCol::Cpu));
    let filter_text = Rc::new(RefCell::new(String::new()));

    let render_procs: Rc<dyn Fn()> = {
        let snap_ref = latest_snap.clone();
        let list_ref = proc_list.clone();
        let sel_pid = selected_pid.clone();
        let sort_ref = sort_col.clone();
        let filt_ref = filter_text.clone();
        let end_b = end_btn.clone();
        let status_l = proc_status.clone();
        Rc::new(move || {
            let snap = snap_ref.borrow();
            let q = filt_ref.borrow().to_lowercase();
            let mut rows: Vec<_> = snap
                .procs
                .iter()
                .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q))
                .cloned()
                .collect();
            match *sort_ref.borrow() {
                SortCol::Name => rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                SortCol::Pid => rows.sort_by_key(|p| p.pid),
                SortCol::Cpu => rows.sort_by(|a, b| b.cpu_pct.partial_cmp(&a.cpu_pct).unwrap_or(std::cmp::Ordering::Equal)),
                SortCol::Rss => rows.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb)),
            }
            for c in list_ref.children() {
                list_ref.remove(&c);
            }
            let cur_pid = sel_pid.borrow().as_ref().map(|(p, _)| *p);
            for p in rows.iter().take(120) {
                let is_sel = cur_pid == Some(p.pid);
                let eb = EventBox::new();
                eb.set_visible_window(false);
                let row = Box::new(Orientation::Horizontal, 8);
                row.set_size_request(-1, 28);
                row.set_app_paintable(true);
                row.connect_draw(move |w, cr| {
                    if is_sel {
                        let a = preferences::accent_rgba();
                        rounded_rect_path(cr, 0.0, 1.0, f64::from(w.allocated_width()), f64::from(w.allocated_height()) - 2.0, 5.0);
                        cr.set_source_rgba(a.0, a.1, a.2, 0.18);
                        let _ = cr.fill();
                    }
                    glib::Propagation::Proceed
                });
                let name = Label::new(Some(&p.name));
                name.set_xalign(0.0);
                name.set_margin_start(8);
                name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                let pid_l = Label::new(Some(&p.pid.to_string()));
                pid_l.set_width_chars(7);
                pid_l.set_xalign(1.0);
                finn_ui::style(&pid_l, "caption");
                let cpu_l = Label::new(Some(&format!("{:.1}%", p.cpu_pct)));
                cpu_l.set_width_chars(7);
                cpu_l.set_xalign(1.0);
                let rss_l = Label::new(Some(&format_bytes(p.rss_kb.saturating_mul(1024))));
                rss_l.set_width_chars(9);
                rss_l.set_xalign(1.0);
                rss_l.set_margin_end(8);
                finn_ui::style(&rss_l, "caption");
                row.pack_start(&name, true, true, 0);
                row.pack_start(&pid_l, false, false, 0);
                row.pack_start(&cpu_l, false, false, 0);
                row.pack_end(&rss_l, false, false, 0);
                eb.add(&row);

                let pid_val = p.pid;
                let pname = p.name.clone();
                let sp = sel_pid.clone();
                let eb_btn = end_b.clone();
                eb.connect_button_release_event(move |_, ev| {
                    if ev.button() == 1 {
                        *sp.borrow_mut() = Some((pid_val, pname.clone()));
                        eb_btn.set_sensitive(pid_val > 1);
                    }
                    glib::Propagation::Stop
                });
                list_ref.add(&eb);
            }
            list_ref.show_all();
            status_l.set_text(&format!("{} processes ({} shown)", snap.procs.len(), rows.len().min(120)));
        })
    };

    // Sort & search handlers.
    for (btn, col) in [
        (&sort_name, SortCol::Name),
        (&sort_pid, SortCol::Pid),
        (&sort_cpu, SortCol::Cpu),
        (&sort_rss, SortCol::Rss),
    ] {
        let sc = sort_col.clone();
        let rp = render_procs.clone();
        btn.connect_clicked(move |_| {
            *sc.borrow_mut() = col;
            rp();
        });
    }
    {
        let ft = filter_text.clone();
        let rp = render_procs.clone();
        proc_search.connect_changed(move |e| {
            *ft.borrow_mut() = e.text().to_string();
            rp();
        });
    }
    {
        let sp = selected_pid.clone();
        let cb = confirm_bar.clone();
        let cl = confirm_lbl.clone();
        let yes = confirm_yes.clone();
        let no = confirm_no.clone();
        end_btn.connect_clicked(move |_| {
            if let Some((pid, ref name)) = *sp.borrow() {
                if pid <= 1 {
                    return;
                }
                cl.set_text(&format!("Send SIGTERM to {name} (PID {pid})?"));
                cb.show();
                cl.show();
                yes.show();
                no.show();
            }
        });
    }
    {
        let cb = confirm_bar.clone();
        confirm_no.connect_clicked(move |_| cb.hide());
    }
    {
        let sp = selected_pid.clone();
        let cb = confirm_bar.clone();
        let st = proc_status.clone();
        let eb = end_btn.clone();
        confirm_yes.connect_clicked(move |_| {
            cb.hide();
            if let Some((pid, name)) = sp.borrow_mut().take() {
                eb.set_sensitive(false);
                match sampler::terminate_pid(pid) {
                    Ok(()) => st.set_text(&format!("Sent SIGTERM to {name} ({pid})")),
                    Err(e) => st.set_text(&e),
                }
            }
        });
    }

    // Periodic 1s live update callback (stops cleanly on window destroy).
    let update_tick = {
        let samp = sampler.clone();
        let lsnap = latest_snap.clone();
        let cpu_g = cpu_g.clone();
        let mem_g = mem_g.clone();
        let net_g = net_g.clone();
        let disk_g = disk_g.clone();
        let mem_big_g = mem_big_g.clone();
        let swap_g = swap_g.clone();
        let io_net_g = io_net_g.clone();
        let io_disk_g = io_disk_g.clone();
        let rp = render_procs.clone();
        let sel_nav = selected_nav.clone();
        let weak_win = glass_win.window().downgrade();
        move || {
            if weak_win.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            let s = samp.borrow_mut().sample();
            cpu_val.set_text(&format!("{:.1}%", s.cpu_pct));
            let used_b = s.mem.used_kb().saturating_mul(1024);
            let total_b = s.mem.total_kb.saturating_mul(1024);
            mem_val.set_text(&format!(
                "{} / {}",
                format_bytes(used_b),
                format_bytes(total_b)
            ));
            net_val.set_text(&format!(
                "↓ {}  ↑ {}",
                format_kbs(s.net_rx_kbs),
                format_kbs(s.net_tx_kbs)
            ));
            disk_val.set_text(&format!(
                "R {}  W {}",
                format_kbs(s.disk_read_kbs),
                format_kbs(s.disk_write_kbs)
            ));
            load_lbl.set_text(&match s.load {
                Some(l) => format!("{:.2}, {:.2}, {:.2}", l.one, l.five, l.fifteen),
                None => "Unavailable".into(),
            });
            uptime_lbl.set_text(&s.uptime_text);

            cpu_g.set_samples(&s.cpu_history);
            mem_g.set_samples(&s.mem_history);
            net_g.set_samples(&s.net_history);
            disk_g.set_samples(&s.disk_history);

            mem_big_val.set_text(&format!("{:.1}%", s.mem.used_percent().unwrap_or(0.0)));
            mem_big_g.set_samples(&s.mem_history);
            let swap_used = s.mem.swap_total_kb.saturating_sub(s.mem.swap_free_kb);
            swap_val.set_text(&format!(
                "{} / {}",
                format_bytes(swap_used * 1024),
                format_bytes(s.mem.swap_total_kb * 1024)
            ));
            swap_g.set_samples(&s.swap_history);
            m_total.set_text(&format_bytes(total_b));
            m_used.set_text(&format_bytes(used_b));
            m_avail.set_text(&format_bytes(s.mem.available_kb * 1024));
            m_free.set_text(&format_bytes(s.mem.free_kb * 1024));
            m_swap.set_text(&format!(
                "{} / {}",
                format_bytes(swap_used * 1024),
                format_bytes(s.mem.swap_total_kb * 1024)
            ));

            io_net_val.set_text(&format!(
                "↓ {}  ↑ {}",
                format_kbs(s.net_rx_kbs),
                format_kbs(s.net_tx_kbs)
            ));
            io_disk_val.set_text(&format!(
                "R {}  W {}",
                format_kbs(s.disk_read_kbs),
                format_kbs(s.disk_write_kbs)
            ));
            io_net_g.set_samples(&s.net_history);
            io_disk_g.set_samples(&s.disk_history);

            for c in iface_grp_holder.children() {
                iface_grp_holder.remove(&c);
            }
            let ig = GlassRowGroup::new();
            for iface in &s.ifaces {
                let v = Label::new(Some(&format!(
                    "RX {} · TX {}",
                    format_bytes(iface.rx_bytes),
                    format_bytes(iface.tx_bytes)
                )));
                ig.add_row(&kv_row(&iface.name, &v));
            }
            iface_grp_holder.pack_start(ig.widget(), false, false, 0);
            iface_grp_holder.show_all();

            *lsnap.borrow_mut() = s;
            if *sel_nav.borrow() == "processes" {
                rp();
            }
            glib::ControlFlow::Continue
        }
    };

    content.pack_start(&hdr_eb, false, false, 0);
    content.pack_start(&stack, true, true, 0);
    shell.pack_start(sidebar.widget(), false, false, 0);
    shell.pack_start(&content, true, true, 0);
    glass_win.set_child(&shell);
    glass_win.show_all();

    let tick = update_tick;
    let _ = tick();
    glib::timeout_add_local(Duration::from_secs(1), tick);
}

fn main() {
    let app = gtk::Application::builder()
        .application_id("org.finnos.Monitor")
        .build();
    app.connect_activate(build_ui);
    app.run_with_args::<&str>(&[]);
}
