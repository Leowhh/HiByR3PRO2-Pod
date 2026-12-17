pub(crate) fn decode(raw: &[u8]) -> Option<String> {
    if raw.len() >= 2 {
        if raw[0] == 0xFF && raw[1] == 0xFE {
            let units: Vec<u16> = raw[2..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
        if raw[0] == 0xFE && raw[1] == 0xFF {
            let units: Vec<u16> = raw[2..]
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    let body = if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &raw[3..]
    } else {
        &raw[..]
    };
    match std::str::from_utf8(body) {
        Ok(s) => Some(s.to_string()),
        // 非 UTF-8：按 GBK 解码（覆盖 GBK/GB2312，绝大多数中文 CUE 都是这种）。
        Err(_) => Some(decode_gbk(body)),
    }
}

/// GBK 双字节解码；无法识别的字节转成替换符，不中断解析。
pub(crate) fn decode_gbk(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            out.push(c as char);
            i += 1;
            continue;
        }
        if i + 1 >= b.len() {
            out.push('\u{FFFD}');
            break;
        }
        let lead = c as usize;
        let trail = b[i + 1] as usize;
        let valid = (0x81..=0xFE).contains(&lead)
            && ((0x40..=0x7E).contains(&trail) || (0x80..=0xFE).contains(&trail));
        if !valid {
            out.push('\u{FFFD}');
            i += 1;
            continue;
        }
        let ti = if trail < 0x7F {
            trail - 0x40
        } else {
            trail - 0x41
        };
        let u = crate::gbk::GBK_TABLE[(lead - 0x81) * 190 + ti];
        match char::from_u32(u as u32) {
            Some(ch) if u != 0 => out.push(ch),
            _ => out.push('\u{FFFD}'),
        }
        i += 2;
    }
    out
}
