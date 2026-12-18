//! Self-contained pure-Rust SVG icons for Files (rasterized in-process via `finn_ui::media`).

pub const FOLDER: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <path d="M5 13C5 10.7909 6.79086 9 9 9H18.2C19.35 9 20.44 9.49 21.2 10.35L23.2 12.6H39C41.2091 12.6 43 14.3909 43 16.6V35C43 37.2091 41.2091 39 39 39H9C6.79086 39 5 37.2091 5 35V13Z" fill="#2A86FF"/>
  <rect x="5" y="16" width="38" height="23" rx="4" fill="#4BA0FF"/>
  <rect x="5" y="16" width="38" height="2.5" fill="#FFFFFF" fill-opacity="0.28"/>
</svg>"##;

pub const FILE_TEXT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <path d="M11 8C11 6.34315 12.3431 5 14 5H29L37 13V40C37 41.6569 35.6569 43 34 43H14C12.3431 43 11 41.6569 11 40V8Z" fill="#F2F4F8" stroke="#CBD2DC" stroke-width="1.5"/>
  <path d="M29 5V13H37" fill="#DCE2EB"/>
  <path d="M16 21H32M16 27H32M16 33H25" stroke="#6E7A8A" stroke-width="2" stroke-linecap="round"/>
</svg>"##;

pub const FILE_CODE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <path d="M11 8C11 6.34315 12.3431 5 14 5H29L37 13V40C37 41.6569 35.6569 43 34 43H14C12.3431 43 11 41.6569 11 40V8Z" fill="#1F2937"/>
  <path d="M29 5V13H37" fill="#374151"/>
  <path d="M20 22L15.5 26.5L20 31M28 22L32.5 26.5L28 31M25.2 20.5L22.8 32.5" stroke="#60A5FA" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const FILE_IMAGE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <rect x="6" y="10" width="36" height="28" rx="4" fill="#E0F2FE" stroke="#7DD3FC" stroke-width="1.5"/>
  <circle cx="16" cy="19" r="3.5" fill="#F59E0B"/>
  <path d="M8 34L17 24L25 31L31 25L40 34V35C40 36.1 39.1 37 38 37H10C8.9 37 8 36.1 8 35V34Z" fill="#0284C7"/>
</svg>"##;

pub const FILE_MEDIA: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <rect x="7" y="9" width="34" height="30" rx="6" fill="#7C3AED"/>
  <path d="M20 17.5L32 24L20 30.5V17.5Z" fill="#FFFFFF"/>
</svg>"##;

pub const FILE_ARCHIVE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <rect x="10" y="7" width="28" height="34" rx="4" fill="#F59E0B"/>
  <rect x="21" y="7" width="6" height="20" fill="#FEF3C7" fill-opacity="0.85"/>
  <rect x="20" y="25" width="8" height="7" rx="1.8" fill="#92400E"/>
</svg>"##;

pub const FILE_GENERIC: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none">
  <path d="M11 8C11 6.34315 12.3431 5 14 5H29L37 13V40C37 41.6569 35.6569 43 34 43H14C12.3431 43 11 41.6569 11 40V8Z" fill="#E5E9F0" stroke="#C5CDD8" stroke-width="1.5"/>
  <path d="M29 5V13H37" fill="#CBD2DC"/>
</svg>"##;

pub const HOME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <path d="M2.5 7L8 2.4L13.5 7V13C13.5 13.4 13.2 13.7 12.8 13.7H9.8V9.6H6.2V13.7H3.2C2.8 13.7 2.5 13.4 2.5 13V7Z" stroke="#000000" stroke-width="1.35" stroke-linejoin="round"/>
</svg>"##;

pub const DRIVE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <rect x="2.2" y="4" width="11.6" height="8" rx="1.8" stroke="#000000" stroke-width="1.35"/>
  <path d="M2.5 9.2H13.5" stroke="#000000" stroke-width="1.2"/>
  <circle cx="11.2" cy="10.7" r="0.7" fill="#000000"/>
</svg>"##;

pub const BACK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <path d="M10 3.5L5.5 8L10 12.5" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const FORWARD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <path d="M6 3.5L10.5 8L6 12.5" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const UP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <path d="M8 12.5V4M4.2 7.6L8 3.8L11.8 7.6" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

pub const SEARCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <circle cx="7.1" cy="7.1" r="4.4" stroke="#000000" stroke-width="1.45"/>
  <path d="M10.6 10.6L13.5 13.5" stroke="#000000" stroke-width="1.45" stroke-linecap="round"/>
</svg>"##;

pub const GRID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <rect x="2.5" y="2.5" width="4.4" height="4.4" rx="1" stroke="#000000" stroke-width="1.3"/>
  <rect x="9.1" y="2.5" width="4.4" height="4.4" rx="1" stroke="#000000" stroke-width="1.3"/>
  <rect x="2.5" y="9.1" width="4.4" height="4.4" rx="1" stroke="#000000" stroke-width="1.3"/>
  <rect x="9.1" y="9.1" width="4.4" height="4.4" rx="1" stroke="#000000" stroke-width="1.3"/>
</svg>"##;

pub const LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none">
  <path d="M3 4H13M3 8H13M3 12H13" stroke="#000000" stroke-width="1.5" stroke-linecap="round"/>
</svg>"##;
