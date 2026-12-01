//! Number text: lexing, classification (int / decimal / double / raw text) and
//! printing. Ports json_num.c's canonical printing and json_engine.c's
//! classifyNumber. Printing uses `ryu` for the shortest digits and `itoa` for
//! integers; the layout is ECMAScript's Number::toString plus ".0".

pub const DEC_SCALE_MAX: u32 = 31;
pub const DEC_DIGITS_MAX: u32 = 18;
const NUM_FAST_DIGITS: u32 = 15;
const NUM_PRINT_DIGITS: u32 = 17;
const NUM_PLAIN_ZEROS: u32 = 5;
const NUM_PLAIN_INT_DIGITS: u32 = 21;

/// One number as it appears in JSON text.
pub struct NumTok<'a> {
    pub s: &'a [u8],
    pub neg: bool,
    pub nint: usize,
    pub nfrac: usize,
    pub v: u64,
    pub overflow: bool,
    pub isint: bool,
    pub hasexp: bool,
    ip: usize,
    fp: usize,
}

#[inline]
fn is_digit(c: u8) -> bool {
    c.wrapping_sub(b'0') < 10
}

/// Scans the JSON number at the start of `p`. Returns the token (its slice is
/// the whole number) or None when no well-formed number starts there.
pub fn lex_number(p: &[u8]) -> Option<NumTok<'_>> {
    let n = p.len();
    let mut i = 0;
    let mut neg = false;
    if n == 0 {
        return None;
    }
    if p[0] == b'-' {
        neg = true;
        i = 1;
        if i >= n {
            return None;
        }
    }
    let ip = i;
    let mut v: u64 = 0;
    let mut overflow = false;
    if p[i] == b'0' {
        i += 1;
    } else if (b'1'..=b'9').contains(&p[i]) {
        let d0 = i;
        while i < n && is_digit(p[i]) {
            match v.checked_mul(10).and_then(|x| x.checked_add((p[i] - b'0') as u64)) {
                Some(x) => v = x,
                None => overflow = true,
            }
            i += 1;
        }
        let _ = d0;
    } else {
        return None;
    }
    let nint = i - ip;
    let mut isint = true;
    let mut hasexp = false;
    let mut nfrac = 0;
    let mut fp = 0;
    if i < n && p[i] == b'.' {
        isint = false;
        i += 1;
        if i >= n || !is_digit(p[i]) {
            return None;
        }
        fp = i;
        while i < n && is_digit(p[i]) {
            i += 1;
        }
        nfrac = i - fp;
    }
    if i < n && (p[i] | 0x20) == b'e' {
        isint = false;
        hasexp = true;
        i += 1;
        if i < n && (p[i] == b'+' || p[i] == b'-') {
            i += 1;
        }
        if i >= n || !is_digit(p[i]) {
            return None;
        }
        while i < n && is_digit(p[i]) {
            i += 1;
        }
    }
    Some(NumTok { s: &p[..i], neg, nint, nfrac, v, overflow, isint, hasexp, ip, fp })
}

pub enum NumClass {
    Int(i64),
    Dec(i64, u32),
    Dbl(f64),
    Raw,
}

/// Parses number text to the correctly rounded double (Rust's parser is exact).
pub fn parse_f64(s: &[u8]) -> f64 {
    // Valid JSON number text is valid UTF-8.
    std::str::from_utf8(s).ok().and_then(|t| t.parse::<f64>().ok()).unwrap_or(f64::NAN)
}

/// Classifies a lexed number exactly as json_engine.c does.
/// The second value is set when the number overflows a double.
pub fn classify(k: &NumTok) -> (NumClass, bool) {
    let text = k.s;
    let mut overflow = false;
    if k.isint {
        if !k.overflow {
            if !k.neg && k.v <= i64::MAX as u64 {
                return (NumClass::Int(k.v as i64), false);
            }
            if k.neg && k.v <= 1u64 << 63 {
                return (NumClass::Int((0u64.wrapping_sub(k.v)) as i64), false);
            }
        }
        if k.nint > 308 {
            overflow = parse_f64(text).is_infinite();
        }
        return (NumClass::Raw, overflow);
    }
    let ipb = &text[k.ip..];
    let fpb = if k.nfrac > 0 { &text[k.fp..k.fp + k.nfrac] } else { &text[0..0] };
    let int_zero = k.nint == 1 && ipb[0] == b'0';
    let mut zeros = 0usize;
    if int_zero {
        while zeros < k.nfrac && fpb[zeros] == b'0' {
            zeros += 1;
        }
    }
    let text_digits = if int_zero { k.nfrac - zeros } else { k.nint + k.nfrac } as u32;
    if !k.hasexp && k.nfrac as u32 <= DEC_SCALE_MAX && text_digits <= DEC_DIGITS_MAX {
        let mut m = k.v;
        for &c in fpb {
            m = m * 10 + (c - b'0') as u64;
        }
        if m != 0 || !k.neg {
            let iv = if k.neg { -(m as i64) } else { m as i64 };
            return (NumClass::Dec(iv, k.nfrac as u32), false);
        }
    }
    let whole = !k.hasexp && k.nfrac == 1 && fpb[0] == b'0';
    let mut sig = text_digits;
    if whole {
        let mut s = k.nint;
        while s > 0 && ipb[s - 1] == b'0' {
            s -= 1;
        }
        sig = s as u32;
    }
    if !k.hasexp && sig <= NUM_FAST_DIGITS {
        let dv = parse_f64(text);
        overflow = dv.is_infinite();
        let trailing_zero = k.nfrac >= 2 && fpb[k.nfrac - 1] == b'0';
        let plain = if whole { k.nint as u32 <= NUM_PLAIN_INT_DIGITS } else { !int_zero || zeros as u32 <= NUM_PLAIN_ZEROS };
        return if !trailing_zero && plain { (NumClass::Dbl(dv), overflow) } else { (NumClass::Raw, overflow) };
    }
    if sig <= NUM_PRINT_DIGITS {
        let dv = parse_f64(text);
        if dv.is_infinite() {
            return (NumClass::Raw, true);
        }
        let mut buf = Vec::with_capacity(32);
        print_f64(dv, &mut buf);
        return if buf == text { (NumClass::Dbl(dv), false) } else { (NumClass::Raw, false) };
    }
    if k.hasexp || k.nint > 308 {
        overflow = parse_f64(text).is_infinite();
    }
    (NumClass::Raw, overflow)
}

/// A computed double is stored as the number its canonical text reads as:
/// a decimal when that text is short plain notation, else the double.
pub fn classify_double(d: f64) -> NumClass {
    let mut buf = Vec::with_capacity(32);
    print_f64(d, &mut buf);
    match lex_number(&buf) {
        Some(k) if k.s.len() == buf.len() => match classify(&k).0 {
            NumClass::Dec(m, s) => NumClass::Dec(m, s),
            _ => NumClass::Dbl(d),
        },
        _ => NumClass::Dbl(d),
    }
}

/// Canonical text of a finite double: shortest round-trip digits laid out as
/// ECMAScript's Number::toString, with ".0" on whole values in plain notation.
pub fn print_f64(d: f64, out: &mut Vec<u8>) {
    if d == 0.0 {
        out.extend_from_slice(if d.is_sign_negative() { b"-0.0" } else { b"0.0" });
        return;
    }
    if d.is_sign_negative() {
        out.push(b'-');
    }
    let mut rb = ryu::Buffer::new();
    let s = rb.format_finite(d.abs()).as_bytes();
    // split mantissa / exponent
    let (mant, exp) = match s.iter().position(|&c| c == b'e') {
        Some(p) => (&s[..p], std::str::from_utf8(&s[p + 1..]).unwrap().parse::<i32>().unwrap()),
        None => (s, 0),
    };
    let dot = mant.iter().position(|&c| c == b'.').unwrap_or(mant.len());
    let mut digits: Vec<u8> = Vec::with_capacity(20);
    digits.extend_from_slice(&mant[..dot]);
    if dot < mant.len() {
        digits.extend_from_slice(&mant[dot + 1..]);
    }
    let mut nn = dot as i32 + exp;
    let lead = digits.iter().take_while(|&&c| c == b'0').count();
    digits.drain(..lead);
    nn -= lead as i32;
    while digits.last() == Some(&b'0') {
        digits.pop();
    }
    let k = digits.len() as i32;
    if k <= nn && nn <= 21 {
        out.extend_from_slice(&digits);
        for _ in 0..(nn - k) {
            out.push(b'0');
        }
        out.extend_from_slice(b".0");
    } else if 0 < nn && nn <= 21 {
        out.extend_from_slice(&digits[..nn as usize]);
        out.push(b'.');
        out.extend_from_slice(&digits[nn as usize..]);
    } else if -6 < nn && nn <= 0 {
        out.extend_from_slice(b"0.");
        for _ in 0..(-nn) {
            out.push(b'0');
        }
        out.extend_from_slice(&digits);
    } else {
        out.push(digits[0]);
        if k > 1 {
            out.push(b'.');
            out.extend_from_slice(&digits[1..]);
        }
        out.push(b'e');
        let e = nn - 1;
        out.push(if e < 0 { b'-' } else { b'+' });
        let mut ib = itoa::Buffer::new();
        out.extend_from_slice(ib.format(e.unsigned_abs()).as_bytes());
    }
}

#[inline]
pub fn print_i64(v: i64, out: &mut Vec<u8>) {
    let mut b = itoa::Buffer::new();
    out.extend_from_slice(b.format(v).as_bytes());
}

/// Text of a decimal: the digits of `m` with the point `scale` places from the right.
pub fn print_dec(m: i64, scale: u32, out: &mut Vec<u8>) {
    let mut b = itoa::Buffer::new();
    let s = b.format(m.unsigned_abs()).as_bytes();
    if m < 0 {
        out.push(b'-');
    }
    let scale = scale as usize;
    if s.len() > scale {
        out.extend_from_slice(&s[..s.len() - scale]);
        out.push(b'.');
        out.extend_from_slice(&s[s.len() - scale..]);
    } else {
        out.extend_from_slice(b"0.");
        for _ in 0..(scale - s.len()) {
            out.push(b'0');
        }
        out.extend_from_slice(s);
    }
}

/// Value of a decimal as a double, correctly rounded.
pub fn dec_to_f64(m: i64, scale: u32) -> f64 {
    const P10: [f64; 23] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19,
        1e20, 1e21, 1e22,
    ];
    if m.unsigned_abs() <= 1u64 << 53 && scale <= 22 {
        return m as f64 / P10[scale as usize];
    }
    let mut b = Vec::with_capacity(48);
    print_dec(m, scale, &mut b);
    parse_f64(&b)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pf(d: f64) -> String {
        let mut v = Vec::new();
        print_f64(d, &mut v);
        String::from_utf8(v).unwrap()
    }
    #[test]
    fn print_layout() {
        assert_eq!(pf(1.5), "1.5");
        assert_eq!(pf(3.0), "3.0");
        assert_eq!(pf(100.0), "100.0");
        assert_eq!(pf(0.000001), "0.000001");
        assert_eq!(pf(1e-7), "1e-7");
        assert_eq!(pf(1.5e-7), "1.5e-7");
        assert_eq!(pf(123456789012345680000.0), "123456789012345680000.0");
        assert_eq!(pf(1e21), "1e+21");
        assert_eq!(pf(1.7976931348623157e308), "1.7976931348623157e+308");
        assert_eq!(pf(-0.0), "-0.0");
        assert_eq!(pf(0.1), "0.1");
        assert_eq!(pf(-65.613617), "-65.613617");
    }
    #[test]
    fn classify_numbers() {
        let c = |s: &str| classify(&lex_number(s.as_bytes()).unwrap()).0;
        assert!(matches!(c("12"), NumClass::Int(12)));
        assert!(matches!(c("-0"), NumClass::Int(0)));
        assert!(matches!(c("1.50"), NumClass::Dec(150, 2)));
        assert!(matches!(c("-65.613616999999977"), NumClass::Dec(-65613616999999977, 15)));
        assert!(matches!(c("1e5"), NumClass::Raw));
        assert!(matches!(c("12345678901234567890"), NumClass::Raw));
        assert!(matches!(c("1.5e-7"), NumClass::Dbl(_)));
        let mut v = Vec::new();
        print_dec(-5, 3, &mut v);
        assert_eq!(v, b"-0.005");
    }
}
