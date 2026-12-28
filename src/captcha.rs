//! Stateless forms use a signed answer and expiry. Tokens remain reusable until expiry.
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use rand::{Rng, seq::SliceRandom};
use sha2::Sha256;

#[derive(Clone)]
pub struct Captcha {
    key: Hmac<Sha256>,
    ttl: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Captcha {
    pub fn new(secret: Option<String>, ttl: u64) -> Self {
        let secret = secret.unwrap_or_else(|| hex::encode(rand::random::<[u8; 16]>()));
        let key = Hmac::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
        Self { key, ttl }
    }

    fn sign(&self, answer: &str, expiry: u64) -> Hmac<Sha256> {
        let mut mac = self.key.clone();
        mac.update(format!("{}|{expiry}", answer.trim().to_lowercase()).as_bytes());
        mac
    }

    pub fn issue(&self) -> (String, String) {
        let mut rng = rand::thread_rng();
        let glyphs = std::array::from_fn(|_| GLYPHS.choose(&mut rng).unwrap());
        let code: String = glyphs.iter().map(|(ch, _)| *ch).collect();
        let expiry = now().saturating_add(self.ttl);
        let sig = self.sign(&code, expiry).finalize().into_bytes();
        (format!("{expiry}.{}", hex::encode(sig)), draw(&glyphs))
    }

    pub fn verify(&self, token: &str, answer: &str) -> bool {
        let Some((expiry, sig)) = token.split_once('.') else {
            return false;
        };
        let Ok(expiry) = expiry.parse::<u64>() else {
            return false;
        };
        if answer.trim().is_empty()
            || expiry <= now()
            || sig.bytes().any(|b| b.is_ascii_uppercase())
        {
            return false;
        }
        let mut tag = [0; 32];
        hex::decode_to_slice(sig, &mut tag).is_ok()
            && self.sign(answer, expiry).verify_slice(&tag).is_ok()
    }
}

// Each row of a 5x7 glyph occupies five bits, with the left pixel first.
// Avoid 0/O and 1/I/L. The binary needs no font files at runtime.
type Glyph = (char, [u8; 7]);
const GLYPHS: &[Glyph] = &[
    ('A', [14, 17, 17, 31, 17, 17, 17]),
    ('B', [30, 17, 17, 30, 17, 17, 30]),
    ('C', [14, 17, 16, 16, 16, 17, 14]),
    ('D', [30, 17, 17, 17, 17, 17, 30]),
    ('E', [31, 16, 16, 30, 16, 16, 31]),
    ('F', [31, 16, 16, 30, 16, 16, 16]),
    ('G', [14, 17, 16, 23, 17, 17, 15]),
    ('H', [17, 17, 17, 31, 17, 17, 17]),
    ('J', [7, 2, 2, 2, 2, 18, 12]),
    ('K', [17, 18, 20, 24, 20, 18, 17]),
    ('M', [17, 27, 21, 21, 17, 17, 17]),
    ('N', [17, 25, 25, 21, 19, 19, 17]),
    ('P', [30, 17, 17, 30, 16, 16, 16]),
    ('Q', [14, 17, 17, 17, 21, 18, 13]),
    ('R', [30, 17, 17, 30, 20, 18, 17]),
    ('S', [15, 16, 16, 14, 1, 1, 30]),
    ('T', [31, 4, 4, 4, 4, 4, 4]),
    ('U', [17, 17, 17, 17, 17, 17, 14]),
    ('V', [17, 17, 17, 17, 17, 10, 4]),
    ('W', [17, 17, 17, 21, 21, 21, 10]),
    ('X', [17, 17, 10, 4, 10, 17, 17]),
    ('Y', [17, 17, 10, 4, 4, 4, 4]),
    ('Z', [31, 1, 2, 4, 8, 16, 31]),
    ('2', [14, 17, 1, 2, 4, 8, 31]),
    ('3', [30, 1, 1, 14, 1, 1, 30]),
    ('4', [2, 6, 10, 18, 31, 2, 2]),
    ('5', [31, 16, 30, 1, 1, 17, 14]),
    ('6', [14, 16, 16, 30, 17, 17, 14]),
    ('7', [31, 1, 2, 4, 8, 8, 8]),
    ('8', [14, 17, 17, 14, 17, 17, 14]),
    ('9', [14, 17, 17, 15, 1, 1, 14]),
];

const WIDTH: usize = 120;
const HEIGHT: usize = 40;
const DATA_URI: &str = "data:image/png;base64,";

fn draw(glyphs: &[&Glyph; 4]) -> String {
    let mut rng = rand::thread_rng();
    let mut pixels = vec![[240, 244, 248]; WIDTH * HEIGHT];
    for _ in 0..6 {
        let left = rng.gen_range(0..HEIGHT);
        let right = rng.gen_range(0..HEIGHT);
        for x in 0..WIDTH {
            let y = (left * (WIDTH - 1 - x) + right * x) / (WIDTH - 1);
            pixels[y * WIDTH + x] = [190, 200, 210];
        }
    }
    for (i, (_, rows)) in glyphs.iter().enumerate() {
        let left = 14 + i * 26;
        let top = rng.gen_range(5..=14);
        let color = [
            rng.gen_range(20..=90),
            rng.gen_range(20..=90),
            rng.gen_range(90..=150),
        ];
        for y in 0..21 {
            for x in 0..15 {
                if rows[y / 3] & (16 >> (x / 3)) != 0 {
                    pixels[(top + y) * WIDTH + left + x] = color;
                }
            }
        }
    }
    let mut buf = Vec::new();
    let mut png = png::Encoder::new(&mut buf, WIDTH as u32, HEIGHT as u32);
    png.set_color(png::ColorType::Rgb);
    png.write_header()
        .unwrap()
        .write_image_data(pixels.as_flattened())
        .unwrap();
    format!("{DATA_URI}{}", STANDARD.encode(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_python_tokens_and_rejects_tampering() {
        // Produced by the original Python captcha.py with CAPTCHA_SECRET=测试密钥;
        // kept so existing tokens stay valid across the rewrite.
        let captcha = Captcha::new(Some("测试密钥".into()), 300);
        let token = "4102444800.aed52fc336be2d1edadb9d9c846e49b8761abda7194d3809110303abf7b65f98";
        assert!(captcha.verify(token, "  Ab2D  "));
        assert!(captcha.verify(token, "ab2d"));
        assert!(!captcha.verify(token, "ab3d"));
        assert!(!captcha.verify(token, ""));
        assert!(!captcha.verify(&token.replace("4102", "4103"), "ab2d"));
        assert!(!captcha.verify(&token.replace("aed5", "bed5"), "ab2d"));
        assert!(!captcha.verify("garbage", "ab2d"));
        assert!(!captcha.verify("4102444800.bad", "ab2d"));
        assert!(!captcha.verify(
            "1.3ca7b43d924a90af5dc2a694b402e8e0812fc81e97e48648c00b3ae1d5e70f0b",
            "abcd"
        ));
    }

    #[test]
    fn issues_a_signed_token_and_four_visible_glyphs() {
        let (token, image) = Captcha::new(None, 300).issue();
        let (expiry, sig) = token.split_once('.').unwrap();
        assert!(expiry.parse::<u64>().unwrap() > now());
        assert_eq!(hex::decode(sig).unwrap().len(), 32);
        let bytes = STANDARD
            .decode(image.strip_prefix(DATA_URI).unwrap())
            .unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (120, 40, png::ColorType::Rgb)
        );
        for x in [14, 40, 66, 92] {
            assert!(
                pixels
                    .chunks_exact(3 * WIDTH)
                    .any(|row| row[x * 3..(x + 15) * 3].iter().any(|&v| v < 100))
            );
        }
    }
}
