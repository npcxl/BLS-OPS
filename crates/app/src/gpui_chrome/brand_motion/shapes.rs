//! Contours from public/airlock-ink.svg, with each viewBox centred at its pivot.
//! GPUI can now transform the same cached monochrome sprites on every frame.
pub(super) const DOT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7.8"/></svg>"#;
pub(super) const MARK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><g transform="translate(5 11.11) scale(.61 .64815)"><path d="M5.8 95.8 27.3 30.7C32.5 14.9 43.3 6 60 6 73.6 6 83.5 12.1 89.4 22.7L44.5 48.62C40.5 50.93 38.36 54.3 37.1 58.5L29.99 81.83Z"/><path d="M60.3 46.33 91.74 28.18Q92.28 29.4 92.7 30.7L118.06 107.46Q120.22 114 113.33 114H87.9L71.49 60.17Q68.79 51.3 60.3 46.33Z"/><path d="M6.67 114Q-.22 114 1.94 107.46L3.05 104.09 62.2 69.94Q64.3 68.73 65 71.05L71.7 93H38.5L32.1 114Z"/></g></svg>"#;
pub(super) const I: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="8 -55 144 144"><path fill-rule="evenodd" d="M73 33H87V85H73Z"/></svg>"#;
pub(super) const R: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="70 14 88 88"><path fill-rule="evenodd" d="M97 33H110.2V42.6C113 35.4 118.8 31.1 130 32V45.6C118.6 44 111 49.1 111 60V85H97Z"/></svg>"#;
pub(super) const L: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="96 10 96 96"><path fill-rule="evenodd" d="M137 12H151V85H137Z"/></svg>"#;
pub(super) const O: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="146 18 80 80"><path fill-rule="evenodd" d="M186 31.7C202.8 31.7 213.5 43.2 213.5 59S202.8 86.3 186 86.3 158.5 74.8 158.5 59 169.2 31.7 186 31.7ZM186 43.3C177.7 43.3 172.6 49.7 172.6 59S177.7 74.7 186 74.7 199.4 68.3 199.4 59 194.3 43.3 186 43.3Z"/></svg>"#;
pub(super) const C: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="204 18 80 80"><path fill-rule="evenodd" d="M269.6 51 256.2 53.3C254.8 47.3 250.6 43.4 244.6 43.4 236.9 43.4 232.1 49.6 232.1 59S237 74.6 244.6 74.6C251 74.6 255 70.6 256.4 64.6L269.8 67C267.5 79.1 258.2 86.3 244.6 86.3 228.5 86.3 218 75 218 59S228.5 31.7 244.6 31.7C258.3 31.7 267.5 39.2 269.6 51Z"/></svg>"#;
pub(super) const K: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="263 18 80 80"><path fill-rule="evenodd" d="M277 12H291V54L310.4 33H327.4L306.7 55 328.5 85H311.6L297.1 64.3 291 70.5V85H277Z"/></svg>"#;

pub(super) const LETTERS: [(&[u8], f32, f32); 6] = [
    (I, 91., 144.),
    (R, 125., 88.),
    (L, 155., 96.),
    (O, 197., 80.),
    (C, 255., 80.),
    (K, 314., 80.),
];
