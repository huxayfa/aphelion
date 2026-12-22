//! Checksums shared across APHELION subsystems.
//!
//! CRC-32 detects accidental corruption (bit errors, truncation). It is
//! **not** a security mechanism: authentication and tamper evidence use
//! HMAC-SHA256 / SHA-256 from established RustCrypto crates.

/// CRC-32/ISO-HDLC (the familiar Ethernet/zlib CRC), table-driven.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc = (crc >> 8) ^ CRC_TABLE[((crc ^ byte as u32) & 0xFF) as usize];
    }
    crc ^ 0xFFFF_FFFF
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_canonical_check_value() {
        // Standard check value for CRC-32/ISO-HDLC.
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_ieee(b""), 0);
    }

    #[test]
    fn detects_every_single_bit_flip() {
        let data = b"aphelion telemetry packet";
        let base = crc32_ieee(data);
        for i in 0..data.len() {
            for bit in 0..8 {
                let mut corrupted = data.to_vec();
                corrupted[i] ^= 1 << bit;
                assert_ne!(
                    crc32_ieee(&corrupted),
                    base,
                    "missed flip at byte {i} bit {bit}"
                );
            }
        }
    }
}
