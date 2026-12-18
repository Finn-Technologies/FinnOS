//! Self-contained monochrome SVG icon bytes rasterized in-process by `finn_ui::media`.

pub const FINNOS_MARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none">
  <rect x="2" y="2" width="8.5" height="8.5" rx="2.5" fill="#000000"/>
  <circle cx="17.75" cy="6.25" r="4.25" fill="#000000"/>
  <path d="M6.25 13.5L7.6 16.4L10.5 17.75L7.6 19.1L6.25 22L4.9 19.1L2 17.75L4.9 16.4L6.25 13.5Z" fill="#000000"/>
  <rect x="14.75" y="14.75" width="6" height="6" rx="0.9" transform="rotate(45 17.75 17.75)" fill="#000000"/>
</svg>"##;

pub const WIFI: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M2.5 7.5C6.8 3.9 13.2 3.9 17.5 7.5M5.3 10.6C8 8.3 12 8.3 14.7 10.6M8.1 13.6C9.2 12.6 10.8 12.6 11.9 13.6" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round"/>
  <circle cx="10" cy="15.8" r="1.1" fill="#ffffff"/>
</svg>"##;

pub const BLUETOOTH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M6 6.8L14 13.2L10 16.5V3.5L14 6.8L6 13.2" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const GLOBE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <circle cx="10" cy="10" r="7" stroke="#ffffff" stroke-width="1.5"/>
  <ellipse cx="10" cy="10" rx="3.1" ry="7" stroke="#ffffff" stroke-width="1.4"/>
  <path d="M3 10H17" stroke="#ffffff" stroke-width="1.4"/>
</svg>"##;

pub const COG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <circle cx="10" cy="10" r="2.6" stroke="#ffffff" stroke-width="1.5"/>
  <path d="M10 3V4.8M10 15.2V17M3 10H4.8M15.2 10H17M5.05 5.05L6.32 6.32M13.68 13.68L14.95 14.95M14.95 5.05L13.68 6.32M6.32 13.68L5.05 14.95" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round"/>
  <circle cx="10" cy="10" r="5.2" stroke="#ffffff" stroke-width="1.4"/>
</svg>"##;

pub const SWATCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <rect x="4" y="3.5" width="5.5" height="13" rx="1.6" fill="#ffffff" fill-opacity="0.95"/>
  <rect x="7.5" y="5" width="5.5" height="12" rx="1.6" transform="rotate(20 7.5 5)" fill="#ffffff" fill-opacity="0.72"/>
  <rect x="11" y="7.5" width="5" height="10" rx="1.6" transform="rotate(42 11 7.5)" fill="#ffffff" fill-opacity="0.52"/>
</svg>"##;

pub const SUN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <circle cx="10" cy="10" r="3.4" fill="#ffffff"/>
  <path d="M10 3V4.6M10 15.4V17M3 10H4.6M15.4 10H17M5.05 5.05L6.2 6.2M13.8 13.8L14.95 14.95M14.95 5.05L13.8 6.2M6.2 13.8L5.05 14.95" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round"/>
</svg>"##;

pub const VOLUME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <path d="M4 8.2H7L10.8 5V15L7 11.8H4C3.5 11.8 3.2 11.5 3.2 11V9C3.2 8.5 3.5 8.2 4 8.2Z" fill="#ffffff"/>
  <path d="M13.3 7.7C14.3 8.9 14.3 11.1 13.3 12.3M15.4 5.8C17.2 8.1 17.2 11.9 15.4 14.2" stroke="#ffffff" stroke-width="1.5" stroke-linecap="round"/>
</svg>"##;

pub const INFO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none">
  <circle cx="10" cy="10" r="7" stroke="#ffffff" stroke-width="1.5"/>
  <circle cx="10" cy="6.6" r="1.05" fill="#ffffff"/>
  <path d="M10 9.4V13.8" stroke="#ffffff" stroke-width="1.6" stroke-linecap="round"/>
</svg>"##;

pub const SEARCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <circle cx="7.1" cy="7.1" r="4.6" stroke="#000000" stroke-width="1.5"/>
  <path d="M10.7 10.7L13.6 13.6" stroke="#000000" stroke-width="1.5" stroke-linecap="round"/>
</svg>"##;

pub const PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14" fill="none">
  <path d="M3.5 2.4L11.2 7L3.5 11.6V2.4Z" fill="#000000"/>
</svg>"##;

pub const CHEVRONS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14" fill="none">
  <path d="M4.5 5.3L7 2.8L9.5 5.3M4.5 8.7L7 11.2L9.5 8.7" stroke="#000000" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;
