//! --firmware diff mode: modified-stock image -> RAM temp-patch payload.
//! RAM writes only; never flashes. Replug recovers stock.
//!
//! Stable 1.4.12 layout (file offset, flash = 0x4000 + offset):
//!   code/vector  0x00000..0x27C14  (flash 0x4000..0x2BC14)
//!   .data LMA    0x27C14..0x2837C  -> RAM 0x20000000..0x20000768
//!   trailer      0x29F80..0x29FB0  (load/size/MD5 metadata)
//! Only .data diffs become RAM writes. Code diffs are classified
//! hookable (vector table) or unsupported and reported; boot is
//! refused unless --allow-partial.

pub const IMAGE_SIZE: usize = 172032;
pub const DATA_OFF: usize = 0x27C14;
pub const DATA_LEN: usize = 0x768;
pub const DATA_RAM: u32 = 0x2000_0000;
pub const TRAILER_OFF: usize = 0x29F80;
pub const VECTOR_LEN: usize = 0x100;
pub const TEMPLATE: &[u8] = include_bytes!("firmware_template.bin");
pub const TEMPLATE_PAD: usize = 256;
const KEY: [u8; 32] = [
    196, 5, 61, 223, 34, 94, 137, 247, 72, 104, 193, 225, 244, 192, 13, 81,
    79, 2, 168, 168, 105, 47, 153, 120, 105, 171, 235, 21, 82, 80, 21, 12,
];

#[derive(Debug, Clone, PartialEq)]
pub enum Class { Ram, Hookable, Unsupported, Metadata }
#[derive(Debug, Clone)]
pub struct Region { pub off: usize, pub len: usize, pub class: Class }
#[derive(Debug)]
pub struct Diff {
    pub regions: Vec<Region>,
    pub ram_bytes: usize,
    pub hookable_bytes: usize,
    pub unsupported_bytes: usize,
    pub metadata_bytes: usize,
    pub payload: Vec<u8>,
}

fn classify(off: usize) -> Class {
    if (DATA_OFF..DATA_OFF + DATA_LEN).contains(&off) { Class::Ram }
    else if off < VECTOR_LEN { Class::Hookable }
    else if (TRAILER_OFF..TRAILER_OFF + 0x30).contains(&off) { Class::Metadata }
    else { Class::Unsupported }
}

pub fn diff(stock: &[u8], modified: &[u8]) -> Result<Diff, String> {
    if stock.len() != IMAGE_SIZE || modified.len() != IMAGE_SIZE {
        return Err(format!("image size must be {IMAGE_SIZE} (stock {}, modified {})",
            stock.len(), modified.len()));
    }
    let mut regions: Vec<Region> = Vec::new();
    let mut i = 0;
    while i < IMAGE_SIZE {
        if stock[i] == modified[i] { i += 1; continue; }
        let class = classify(i);
        let start = i;
        // extend, merging gaps <=8 within same class (record overhead)
        let mut last = i;
        i += 1;
        while i < IMAGE_SIZE {
            if stock[i] != modified[i] && classify(i) == class { last = i; i += 1; }
            else if i - last <= 8 && classify(i) == class { i += 1; }
            else { break; }
        }
        regions.push(Region { off: start, len: last - start + 1, class });
    }
    let (mut ram, mut hook, mut unsup, mut meta) = (0, 0, 0, 0);
    for r in &regions {
        match r.class {
            Class::Ram => ram += r.len,
            Class::Hookable => hook += r.len,
            Class::Unsupported => unsup += r.len,
            Class::Metadata => meta += r.len,
        }
    }
    // payload: template padded to 256 + records + terminator
    if TEMPLATE.len() > TEMPLATE_PAD { return Err("template too big".into()); }
    let mut payload = TEMPLATE.to_vec();
    payload.resize(TEMPLATE_PAD, 0);
    for r in regions.iter().filter(|r| r.class == Class::Ram) {
        let addr = DATA_RAM + (r.off - DATA_OFF) as u32;
        payload.extend_from_slice(&addr.to_le_bytes());
        payload.extend_from_slice(&(r.len as u32).to_le_bytes());
        payload.extend_from_slice(&modified[r.off..r.off + r.len]);
        while payload.len() % 4 != 0 { payload.push(0); }
    }
    payload.extend_from_slice(&0u32.to_le_bytes());
    Ok(Diff { regions, ram_bytes: ram, hookable_bytes: hook,
        unsupported_bytes: unsup, metadata_bytes: meta, payload })
}

impl Diff {
    pub fn report(&self) -> String {
        let total = self.ram_bytes + self.hookable_bytes
            + self.unsupported_bytes + self.metadata_bytes;
        let mut s = format!(
            "firmware diff: {} region(s), {} changed byte(s) ({:.2}% of image)\n",
            self.regions.len(), total, total as f64 * 100.0 / IMAGE_SIZE as f64);
        for r in &self.regions {
            let (kind, dest) = match r.class {
                Class::Ram => ("RAM patch  ", format!("-> RAM {:#010x}",
                    DATA_RAM + (r.off - DATA_OFF) as u32)),
                Class::Hookable => ("HOOKABLE   ", "vector table; mtvec RAM table could redirect (not applied)".into()),
                Class::Unsupported => ("UNSUPPORTED", format!("flash code {:#x}; cannot patch flash from RAM",
                    0x4000 + r.off)),
                Class::Metadata => ("metadata   ", "trailer load/size/MD5; ignored".into()),
            };
            s += &format!("  {kind} file {:#08x} len {:>6} {dest}\n", r.off, r.len);
        }
        s += &format!("  payload: {} bytes (template {} + records), cap 12288\n",
            self.payload.len(), TEMPLATE_PAD);
        s
    }
    pub fn blocking(&self) -> usize { self.hookable_bytes + self.unsupported_bytes }
}

/// Accept encrypted CDN image or decrypted image; return decrypted.
/// Detection: trailer load addr + MD5(md5(decrypted[:size])) valid.
pub fn to_decrypted(img: &[u8]) -> Result<Vec<u8>, String> {
    if img.len() != IMAGE_SIZE {
        return Err(format!("firmware image is {} bytes, expected {IMAGE_SIZE}", img.len()));
    }
    if valid_decrypted(img) { return Ok(img.to_vec()); }
    let dec = aes256_cbc_decrypt(img);
    if valid_decrypted(&dec) { return Ok(dec); }
    Err("image is neither valid decrypted stable image nor AES-decryptable CDN image (wrong model/version?)".into())
}

fn valid_decrypted(img: &[u8]) -> bool {
    if img.len() != IMAGE_SIZE { return false; }
    let load = u32::from_le_bytes(img[TRAILER_OFF..TRAILER_OFF + 4].try_into().unwrap());
    let size = u32::from_le_bytes(img[TRAILER_OFF + 4..TRAILER_OFF + 8].try_into().unwrap()) as usize;
    if load != 0x4000 || size == 0 || size > TRAILER_OFF { return false; }
    md5(&img[..size]) == img[TRAILER_OFF + 0x20..TRAILER_OFF + 0x30]
}

// ---- MD5 (RFC 1321, std-only) ----
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7,12,17,22,7,12,17,22,7,12,17,22,7,12,17,22,
        5,9,14,20,5,9,14,20,5,9,14,20,5,9,14,20,
        4,11,16,23,4,11,16,23,4,11,16,23,4,11,16,23,
        6,10,15,21,6,10,15,21,6,10,15,21,6,10,15,21];
    const K: [u32; 64] = [
        0xd76aa478,0xe8c7b756,0x242070db,0xc1bdceee,0xf57c0faf,0x4787c62a,0xa8304613,0xfd469501,
        0x698098d8,0x8b44f7af,0xffff5bb1,0x895cd7be,0x6b901122,0xfd987193,0xa679438e,0x49b40821,
        0xf61e2562,0xc040b340,0x265e5a51,0xe9b6c7aa,0xd62f105d,0x02441453,0xd8a1e681,0xe7d3fbc8,
        0x21e1cde6,0xc33707d6,0xf4d50d87,0x455a14ed,0xa9e3e905,0xfcefa3f8,0x676f02d9,0x8d2a4c8a,
        0xfffa3942,0x8771f681,0x6d9d6122,0xfde5380c,0xa4beea44,0x4bdecfa9,0xf6bb4b60,0xbebfbc70,
        0x289b7ec6,0xeaa127fa,0xd4ef3085,0x04881d05,0xd9d4d039,0xe6db99e5,0x1fa27cf8,0xc4ac5665,
        0xf4292244,0x432aff97,0xab9423a7,0xfc93a039,0x655b59c3,0x8f0ccc92,0xffeff47d,0x85845dd1,
        0x6fa87e4f,0xfe2ce6e0,0xa3014314,0x4e0811a1,0xf7537e82,0xbd3af235,0x2ad7d2bb,0xeb86d391];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.chunks_exact(64) {
        let m: Vec<u32> = chunk.chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d; d = c; c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i])
                .wrapping_add(m[g]).rotate_left(S[i]));
            a = tmp;
        }
        a0 = a0.wrapping_add(a); b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c); d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

// ---- AES-256-CBC decrypt, zero IV (std-only, tables generated) ----
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    while b != 0 {
        if b & 1 != 0 { r ^= a; }
        a = if a & 0x80 != 0 { (a << 1) ^ 0x1b } else { a << 1 };
        b >>= 1;
    }
    r
}
fn sbox() -> ([u8; 256], [u8; 256]) {
    let mut s = [0u8; 256]; let mut inv = [0u8; 256];
    for i in 0..256usize {
        let x = i as u8;
        let mut inverse = 0u8;
        if x != 0 {
            let mut p = 1u8;
            for _ in 0..254 { p = gf_mul(p, x); }
            inverse = p;
        }
        let mut y = inverse;
        for r in 1..5 { y ^= inverse.rotate_left(r); }
        y ^= 0x63;
        s[i] = y; inv[y as usize] = x;
    }
    (s, inv)
}
pub fn aes256_cbc_decrypt(data: &[u8]) -> Vec<u8> {
    let (s, inv_s) = sbox();
    // key expansion, Nk=8 Nr=14
    let mut w = [[0u8; 4]; 60];
    for i in 0..8 { w[i].copy_from_slice(&KEY[i * 4..i * 4 + 4]); }
    let rcon = [1u8,2,4,8,16,32,64];
    for i in 8..60 {
        let mut t = w[i - 1];
        if i % 8 == 0 {
            t = [s[t[1] as usize] ^ rcon[i / 8 - 1], s[t[2] as usize],
                 s[t[3] as usize], s[t[0] as usize]];
        } else if i % 8 == 4 {
            t = [s[t[0] as usize], s[t[1] as usize], s[t[2] as usize], s[t[3] as usize]];
        }
        for j in 0..4 { w[i][j] = w[i - 8][j] ^ t[j]; }
    }
    let mut out = Vec::with_capacity(data.len());
    let mut prev = [0u8; 16];
    for block in data.chunks_exact(16) {
        let mut st = [0u8; 16];
        st.copy_from_slice(block);
        let add_rk = |st: &mut [u8; 16], round: usize| {
            for c in 0..4 { for r in 0..4 {
                st[c * 4 + r] ^= w[round * 4 + c][r];
            } }
        };
        add_rk(&mut st, 14);
        for round in (1..14).rev() {
            // inv shift rows + inv sub
            let old = st;
            for r in 0..4 { for c in 0..4 {
                st[c * 4 + r] = inv_s[old[((c + 4 - r) % 4) * 4 + r] as usize];
            } }
            add_rk(&mut st, round);
            // inv mix columns
            for c in 0..4 {
                let a = [st[c*4], st[c*4+1], st[c*4+2], st[c*4+3]];
                st[c*4]   = gf_mul(a[0],14)^gf_mul(a[1],11)^gf_mul(a[2],13)^gf_mul(a[3],9);
                st[c*4+1] = gf_mul(a[0],9)^gf_mul(a[1],14)^gf_mul(a[2],11)^gf_mul(a[3],13);
                st[c*4+2] = gf_mul(a[0],13)^gf_mul(a[1],9)^gf_mul(a[2],14)^gf_mul(a[3],11);
                st[c*4+3] = gf_mul(a[0],11)^gf_mul(a[1],13)^gf_mul(a[2],9)^gf_mul(a[3],14);
            }
        }
        let old = st;
        for r in 0..4 { for c in 0..4 {
            st[c * 4 + r] = inv_s[old[((c + 4 - r) % 4) * 4 + r] as usize];
        } }
        add_rk(&mut st, 0);
        for i in 0..16 { out.push(st[i] ^ prev[i]); }
        prev.copy_from_slice(block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn md5_vectors() {
        assert_eq!(md5(b""), [0xd4,0x1d,0x8c,0xd9,0x8f,0x00,0xb2,0x04,
                               0xe9,0x80,0x09,0x98,0xec,0xf8,0x42,0x7e]);
        assert_eq!(md5(b"abc"), [0x90,0x01,0x50,0x98,0x3c,0xd2,0x4f,0xb0,
                                  0xd6,0x96,0x3f,0x7d,0x28,0xe1,0x7f,0x72]);
    }
    #[test]
    fn diff_classification_and_payload() {
        let stock = vec![0u8; IMAGE_SIZE];
        let mut modified = stock.clone();
        modified[DATA_OFF + 12] = 0x99;       // bcdDevice in .data
        modified[DATA_OFF + 0x100] = 0x42;    // config byte in .data
        modified[0x40] = 0x11;                // vector table
        modified[0x1000] = 0x22;              // flash code
        modified[TRAILER_OFF + 0x10] = 0x33;  // MD5 trailer
        let d = diff(&stock, &modified).unwrap();
        assert_eq!(d.ram_bytes, 2);
        assert_eq!(d.hookable_bytes, 1);
        assert_eq!(d.unsupported_bytes, 1);
        assert_eq!(d.metadata_bytes, 1);
        assert_eq!(d.blocking(), 2);
        // payload records: parse back
        let mut p = TEMPLATE_PAD;
        let mut seen = Vec::new();
        loop {
            let addr = u32::from_le_bytes(d.payload[p..p+4].try_into().unwrap());
            if addr == 0 { break; }
            let len = u32::from_le_bytes(d.payload[p+4..p+8].try_into().unwrap()) as usize;
            seen.push((addr, d.payload[p+8..p+8+len].to_vec()));
            p += 8 + ((len + 3) & !3);
        }
        assert_eq!(seen, vec![(DATA_RAM + 12, vec![0x99]),
                              (DATA_RAM + 0x100, vec![0x42])]);
        assert!(d.payload.len() <= 12288);
        assert!(d.report().contains("UNSUPPORTED"));
    }
    #[test]
    fn identical_images_empty_payload_records() {
        let stock = vec![7u8; IMAGE_SIZE];
        let d = diff(&stock, &stock).unwrap();
        assert_eq!(d.regions.len(), 0);
        assert_eq!(d.payload.len(), TEMPLATE_PAD + 4);
    }
}
