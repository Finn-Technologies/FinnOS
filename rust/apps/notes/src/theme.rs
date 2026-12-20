//! App-specific live CSS stylesheet for FinnOS Notes, synced to `finn_ui::preferences`.

use finn_ui::{gtk::{self, prelude::CssProviderExt}, preferences};

fn build_css(pref: &preferences::Preferences) -> String {
    let accent = pref
        .accent
        .as_deref()
        .unwrap_or("#0066DB");
    if pref.dark {
        format!(
            r#"
.notes-search {{
    background: rgba(255, 255, 255, 0.08);
    color: #F5F7FA;
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 100px;
    min-height: 30px;
    padding: 0 10px;
    font-size: 13px;
}}
.notes-search:focus {{ border-color: {accent}; }}
.notes-sidebar-title {{ font-size: 18px; font-weight: 600; color: #F5F7FA; }}
.notes-icon-btn {{
    background: rgba(255, 255, 255, 0.09);
    color: #F5F7FA;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px;
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    font-size: 16px;
    box-shadow: none;
}}
.notes-icon-btn:hover {{ background: rgba(255, 255, 255, 0.16); }}
.notes-ai-btn {{
    background: rgba(45, 212, 191, 0.12);
    color: #5EEAD4;
    border: 1px solid rgba(45, 212, 191, 0.26);
    border-radius: 9px;
    min-width: 30px;
    min-height: 28px;
    padding: 0;
    box-shadow: none;
}}
.notes-ai-btn:hover {{ background: rgba(45, 212, 191, 0.20); border-color: rgba(45, 212, 191, 0.42); }}
.notes-ai-btn:active {{ background: rgba(45, 212, 191, 0.28); }}
.notes-list, .notes-list row {{ background: transparent; }}
.notes-list row {{ border-radius: 8px; margin: 2px 0; padding: 0; }}
.notes-card {{
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 8px;
    padding: 8px 10px;
}}
.notes-list row:hover .notes-card {{ background: rgba(255, 255, 255, 0.09); }}
.notes-list row:selected .notes-card {{
    background: alpha({accent}, 0.24);
    border-color: alpha({accent}, 0.48);
}}
.notes-card-title {{ font-size: 13px; font-weight: 600; color: #F5F7FA; }}
.notes-card-snippet {{ font-size: 12px; color: #9BA4B5; }}
.notes-card-time {{ font-size: 11px; color: #7F899B; }}
.notes-del-btn {{
    background: transparent;
    color: #9BA4B5;
    border: none;
    border-radius: 6px;
    min-width: 22px;
    min-height: 22px;
    padding: 0 4px;
    font-size: 11px;
    box-shadow: none;
}}
.notes-del-btn:hover {{ background: rgba(239, 68, 68, 0.22); color: #FCA5A5; }}
.notes-del-btn.confirming {{ background: rgba(220, 38, 38, 0.85); color: #FFFFFF; padding: 0 6px; }}
.notes-header-title {{ font-size: 15px; font-weight: 600; color: #F5F7FA; }}
.notes-badge {{
    font-size: 11px;
    font-weight: 500;
    border-radius: 100px;
    padding: 2px 9px;
    background: rgba(34, 197, 94, 0.18);
    color: #86EFAC;
}}
.notes-badge.dirty {{ background: rgba(245, 158, 11, 0.22); color: #FCD34D; }}
.notes-badge.error {{ background: rgba(239, 68, 68, 0.22); color: #FCA5A5; }}
.notes-action-btn {{
    background: rgba(255, 255, 255, 0.08);
    color: #F5F7FA;
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 8px;
    min-height: 28px;
    padding: 0 11px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}}
.notes-action-btn:hover {{ background: rgba(255, 255, 255, 0.14); }}
.notes-action-btn.primary {{
    background: {accent};
    color: #FFFFFF;
    border-color: transparent;
}}
.notes-action-btn.primary:hover {{ background: shade({accent}, 1.12); }}
.notes-action-btn.danger {{ background: rgba(220, 38, 38, 0.88); color: #FFFFFF; border-color: transparent; }}
.notes-editor-wrap {{
    background: rgba(15, 19, 27, 0.56);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 10px;
}}
.notes-editor, .notes-editor text {{
    background: transparent;
    color: #F5F7FA;
    font-family: "Fixel Display", sans-serif;
    font-size: 15px;
    caret-color: {accent};
}}
.notes-confirm-bar {{
    background: rgba(245, 158, 11, 0.18);
    border: 1px solid rgba(245, 158, 11, 0.36);
    border-radius: 8px;
    padding: 6px 10px;
}}
.notes-confirm-bar label {{ color: #FDE68A; font-size: 12px; font-weight: 500; }}
.notes-footer {{
    background: rgba(255, 255, 255, 0.05);
    border-top: 1px solid rgba(255, 255, 255, 0.08);
    padding: 5px 14px;
}}
.notes-footer label {{ font-size: 12px; color: #9BA4B5; }}
popover.ds-ctx, popover.ds-ctx.background {{
    background-color: rgba(23, 27, 36, 0.96);
    border: 1px solid rgba(255, 255, 255, 0.13);
    border-radius: 8px;
    padding: 6px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.38);
}}
popover.ds-ctx > contents {{ background-color: transparent; padding: 0; }}
.ds-ctx-row {{
    background: transparent;
    background-image: none;
    border: none;
    box-shadow: none;
    text-shadow: none;
    padding: 0 10px;
    min-height: 30px;
    border-radius: 6px;
}}
.ds-ctx-row:hover {{ background-color: rgba(255, 255, 255, 0.08); }}
.ds-ctx-row label {{ color: #F5F7FA; font-size: 13px; }}
.ds-ctx-intel {{
    background-color: rgba(45, 221, 207, 0.14);
    border: 1px solid rgba(45, 221, 207, 0.30);
}}
.ds-ctx-intel:hover {{ background-color: rgba(45, 221, 207, 0.22); }}
.ds-ctx-intel label {{ color: #2DDDCF; font-size: 13px; font-weight: 500; }}
.ds-ctx-sep {{ background-color: rgba(255, 255, 255, 0.08); min-height: 1px; margin: 4px 8px; }}
"#
        )
    } else {
        format!(
            r#"
.notes-search {{
    background: rgba(255, 255, 255, 0.78);
    color: #0F141A;
    border: 1px solid rgba(0, 0, 0, 0.09);
    border-radius: 100px;
    min-height: 30px;
    padding: 0 10px;
    font-size: 13px;
}}
.notes-search:focus {{ border-color: {accent}; }}
.notes-sidebar-title {{ font-size: 18px; font-weight: 600; color: #0F141A; }}
.notes-icon-btn {{
    background: rgba(255, 255, 255, 0.85);
    color: #0F141A;
    border: 1px solid rgba(0, 0, 0, 0.09);
    border-radius: 8px;
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    font-size: 16px;
    box-shadow: none;
}}
.notes-icon-btn:hover {{ background: rgba(0, 0, 0, 0.07); }}
.notes-ai-btn {{
    background: rgba(13, 148, 136, 0.10);
    color: #0B5F59;
    border: 1px solid rgba(13, 148, 136, 0.24);
    border-radius: 9px;
    min-width: 30px;
    min-height: 28px;
    padding: 0;
    box-shadow: none;
}}
.notes-ai-btn:hover {{ background: rgba(13, 148, 136, 0.18); border-color: rgba(13, 148, 136, 0.38); }}
.notes-ai-btn:active {{ background: rgba(13, 148, 136, 0.26); }}
.notes-list, .notes-list row {{ background: transparent; }}
.notes-list row {{ border-radius: 8px; margin: 2px 0; padding: 0; }}
.notes-card {{
    background: rgba(255, 255, 255, 0.56);
    border: 1px solid rgba(0, 0, 0, 0.05);
    border-radius: 8px;
    padding: 8px 10px;
}}
.notes-list row:hover .notes-card {{ background: rgba(255, 255, 255, 0.82); }}
.notes-list row:selected .notes-card {{
    background: alpha({accent}, 0.14);
    border-color: alpha({accent}, 0.34);
}}
.notes-card-title {{ font-size: 13px; font-weight: 600; color: #0F141A; }}
.notes-card-snippet {{ font-size: 12px; color: #566070; }}
.notes-card-time {{ font-size: 11px; color: #757E8E; }}
.notes-del-btn {{
    background: transparent;
    color: #6B7280;
    border: none;
    border-radius: 6px;
    min-width: 22px;
    min-height: 22px;
    padding: 0 4px;
    font-size: 11px;
    box-shadow: none;
}}
.notes-del-btn:hover {{ background: rgba(220, 38, 38, 0.12); color: #B91C1C; }}
.notes-del-btn.confirming {{ background: #DC2626; color: #FFFFFF; padding: 0 6px; }}
.notes-header-title {{ font-size: 15px; font-weight: 600; color: #0F141A; }}
.notes-badge {{
    font-size: 11px;
    font-weight: 500;
    border-radius: 100px;
    padding: 2px 9px;
    background: rgba(22, 163, 74, 0.14);
    color: #15803D;
}}
.notes-badge.dirty {{ background: rgba(217, 119, 6, 0.16); color: #B45309; }}
.notes-badge.error {{ background: rgba(220, 38, 38, 0.14); color: #B91C1C; }}
.notes-action-btn {{
    background: rgba(255, 255, 255, 0.78);
    color: #0F141A;
    border: 1px solid rgba(0, 0, 0, 0.09);
    border-radius: 8px;
    min-height: 28px;
    padding: 0 11px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}}
.notes-action-btn:hover {{ background: rgba(0, 0, 0, 0.06); }}
.notes-action-btn.primary {{
    background: {accent};
    color: #FFFFFF;
    border-color: transparent;
}}
.notes-action-btn.primary:hover {{ background: shade({accent}, 1.08); }}
.notes-action-btn.danger {{ background: #DC2626; color: #FFFFFF; border-color: transparent; }}
.notes-editor-wrap {{
    background: rgba(255, 255, 255, 0.72);
    border: 1px solid rgba(0, 0, 0, 0.07);
    border-radius: 10px;
}}
.notes-editor, .notes-editor text {{
    background: transparent;
    color: #0F141A;
    font-family: "Fixel Display", sans-serif;
    font-size: 15px;
    caret-color: {accent};
}}
.notes-confirm-bar {{
    background: rgba(254, 243, 199, 0.90);
    border: 1px solid rgba(217, 119, 6, 0.30);
    border-radius: 8px;
    padding: 6px 10px;
}}
.notes-confirm-bar label {{ color: #92400E; font-size: 12px; font-weight: 500; }}
.notes-footer {{
    background: rgba(255, 255, 255, 0.45);
    border-top: 1px solid rgba(0, 0, 0, 0.06);
    padding: 5px 14px;
}}
.notes-footer label {{ font-size: 12px; color: #5B6472; }}
popover.ds-ctx, popover.ds-ctx.background {{
    background-color: rgba(251, 251, 253, 0.96);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 8px;
    padding: 6px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.16);
}}
popover.ds-ctx > contents {{ background-color: transparent; padding: 0; }}
.ds-ctx-row {{
    background: transparent;
    background-image: none;
    border: none;
    box-shadow: none;
    text-shadow: none;
    padding: 0 10px;
    min-height: 30px;
    border-radius: 6px;
}}
.ds-ctx-row:hover {{ background-color: rgba(15, 20, 26, 0.06); }}
.ds-ctx-row label {{ color: #0F141A; font-size: 13px; }}
.ds-ctx-intel {{
    background-color: rgba(13, 148, 136, 0.10);
    border: 1px solid rgba(13, 148, 136, 0.28);
}}
.ds-ctx-intel:hover {{ background-color: rgba(13, 148, 136, 0.18); }}
.ds-ctx-intel label {{ color: #0D9488; font-size: 13px; font-weight: 500; }}
.ds-ctx-sep {{ background-color: rgba(0, 0, 0, 0.06); min-height: 1px; margin: 4px 8px; }}
"#
        )
    }
}

pub fn install(window: &gtk::Window) {
    let provider = gtk::CssProvider::new();
    let initial = preferences::current();
    let _ = provider.load_from_data(build_css(&initial).as_bytes());
    if let Some(screen) = gtk::gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    preferences::subscribe_widget(window, move |_, pref| {
        let _ = provider.load_from_data(build_css(pref).as_bytes());
    });
}
