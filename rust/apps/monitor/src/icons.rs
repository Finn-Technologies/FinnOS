//! Self-contained monochrome SVG icons for Monitor sidebar (rasterized in-process).

pub const OVERVIEW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <path d="M2.5 11.2L5.5 6.8L8.8 11.8L11.6 4.8L15.5 10.5" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const PROCESSES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <path d="M3.2 5H14.8M3.2 9H14.8M3.2 13H10.5" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round"/>
</svg>"##;

pub const MEMORY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <rect x="2.8" y="4.8" width="12.4" height="8.4" rx="1.6" stroke="#ffffff" stroke-width="1.5"/>
  <path d="M6 7.5V10.5M9 7.5V10.5M12 7.5V10.5" stroke="#ffffff" stroke-width="1.5" stroke-linecap="round"/>
</svg>"##;

pub const NET_DISK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <path d="M6 3.5V14.5M6 3.5L3.6 5.9M6 3.5L8.4 5.9M12 14.5V3.5M12 14.5L9.6 12.1M12 14.5L14.4 12.1" stroke="#ffffff" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;
