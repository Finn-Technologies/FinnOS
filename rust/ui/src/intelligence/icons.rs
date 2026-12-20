//! Inline SVG glyphs for the Writing Tools panel. Rendered in-process by
//! `finn_ui::media` and tinted to the active ink color.

pub const PROOFREAD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"><circle cx="10.4" cy="10.4" r="6.4"/><path d="M15.2 15.2 20.5 20.5"/><path d="M7.6 8.4h5.6M7.6 10.7h4.2M7.6 13h5"/></svg>"##;

pub const REWRITE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"><path d="M19.4 11.2A7.5 7.5 0 1 0 17.3 16.6"/><path d="M19.6 5.4v4.6h-4.6"/><path d="M12 8.4l1.05 2.55L15.6 12l-2.55 1.05L12 15.6l-1.05-2.55L8.4 12l2.55-1.05z"/></svg>"##;

pub const FRIENDLY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.2"/><path d="M8.8 9.7h.01M15.2 9.7h.01" stroke-width="2.1"/><path d="M8.4 14.1c.8 1.5 2 2.3 3.6 2.3s2.8-.8 3.6-2.3"/></svg>"##;

pub const PROFESSIONAL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3.2" y="7.4" width="17.6" height="12.2" rx="2.6"/><path d="M9 7.4V6.1a2 2 0 0 1 2-2h2a2 2 0 0 1 2 2v1.3"/><path d="M3.2 12.6h17.6"/><path d="M10.3 12.6h3.4"/></svg>"##;

pub const CONCISE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5.2v13.6"/><path d="M7.2 8.2 12 12l-4.8 3.8"/><path d="M16.8 8.2 12 12l4.8 3.8"/></svg>"##;

pub const SUMMARY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2.2" stroke-linecap="round"><path d="M6.5 7.4h11"/><path d="M6.5 12h8"/><path d="M6.5 16.6h11"/></svg>"##;

pub const KEY_POINTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.9" stroke-linecap="round"><path d="M6 7.4h.01M6 12h.01M6 16.6h.01" stroke-width="2.4"/><path d="M10 7.4h8"/><path d="M10 12h8"/><path d="M10 16.6h8"/></svg>"##;

pub const TABLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="4.2" y="5.2" width="15.6" height="13.6" rx="2"/><path d="M4.2 9.8h15.6M4.2 14h15.6M12 5.2v13.6"/></svg>"##;

pub const LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.7" stroke-linecap="round"><path d="M5.4 7.4h2.4M5.4 12h2.4M5.4 16.6h2.4"/><path d="M10.8 7.4h7.8M10.8 12h7.8M10.8 16.6h7.8"/></svg>"##;

pub const TRANSLATE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6.2h8.6M8.3 4.6v1.6"/><path d="M10.6 6.2c-.8 3.4-2.7 6-5.4 7.4"/><path d="M6.4 9.4c1 1.7 2.6 3.1 4.6 4"/><path d="M13.2 20l3.6-8.8L20.4 20"/><path d="M14.5 17.2h4.6"/></svg>"##;

pub const ASK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M20.4 11.4c0 4.4-3.7 8-8.2 8-1.2 0-2.4-.3-3.4-.8L4 20l1.2-4.2c-.7-1.2-1-2.6-1-4.2 0-4.4 3.7-8 8.2-8 4.5 0 8 3.6 8 7.8Z"/><path d="M9 11.5h.01M12 11.5h.01M15 11.5h.01" stroke-width="2"/></svg>"##;
