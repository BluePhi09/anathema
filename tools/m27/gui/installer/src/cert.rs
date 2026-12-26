//! A certificate file for a network whose certificate comes from a private authority. The file is untrusted input:
//! it has a size limit, everything in it is taken apart here, and what reaches wpa_supplicant is written anew from
//! the certificates found, never the file itself. It only says what the network's server is checked against.

/// Larger than any certificate chain or eduroam profile.
pub const MAX_FILE: usize = 1 << 20;
const MAX_CERTS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CertError {
    TooLarge,
    /// not a certificate file, or a damaged one
    Damaged,
}

/// The file names that are offered. `._name` is what macOS leaves beside a file on a FAT drive.
pub fn is_cert_name(name: &str) -> bool {
    !name.starts_with('.') && name.rsplit_once('.').is_some_and(|(_, e)| ["pem", "crt", "cer", "der", "mobileconfig"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// The certificates of a PEM file, a DER file or an Apple configuration profile (signed or not), as one PEM text.
pub fn read(data: &[u8]) -> Result<String, CertError> {
    if data.len() > MAX_FILE {
        return Err(CertError::TooLarge);
    }
    let certs = if find(data, b"<plist").is_some() {
        from_profile(data)?
    } else if find(data, b"-----BEGIN ").is_some() {
        from_pem(data)?
    } else if is_certificate(data) {
        vec![data.to_vec()]
    } else {
        return Err(CertError::Damaged);
    };
    if certs.is_empty() || certs.len() > MAX_CERTS {
        return Err(CertError::Damaged);
    }
    Ok(certs.iter().map(|c| to_pem(c)).collect())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Every certificate block has to be whole; other blocks (a key, say) are passed over.
fn from_pem(mut data: &[u8]) -> Result<Vec<Vec<u8>>, CertError> {
    const BEGIN: &[u8] = b"-----BEGIN CERTIFICATE-----";
    let mut v = Vec::new();
    while let Some(at) = find(data, BEGIN) {
        data = &data[at + BEGIN.len()..];
        let end = find(data, b"-----END CERTIFICATE-----").ok_or(CertError::Damaged)?;
        let der = unbase64(&data[..end]).filter(|d| is_certificate(d)).ok_or(CertError::Damaged)?;
        v.push(der);
        data = &data[end..];
        if v.len() > MAX_CERTS {
            break;
        }
    }
    Ok(v)
}

/// The certificates among a profile's `<data>` values. A signed profile carries the XML as it is.
fn from_profile(data: &[u8]) -> Result<Vec<Vec<u8>>, CertError> {
    let mut rest = &data[find(data, b"<plist").ok_or(CertError::Damaged)?..];
    rest = &rest[..find(rest, b"</plist>").ok_or(CertError::Damaged)?];
    let mut v = Vec::new();
    while let Some(at) = find(rest, b"<data>") {
        rest = &rest[at + 6..];
        let end = find(rest, b"</data>").ok_or(CertError::Damaged)?;
        let der = unbase64(&rest[..end]).ok_or(CertError::Damaged)?;
        // other data (a client identity, a picture) is not a certificate by its shape
        if is_certificate(&der) {
            v.push(der);
        }
        rest = &rest[end..];
    }
    Ok(v)
}

/// One DER item: its tag, its content and what follows it.
fn item(d: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, d) = d.split_first()?;
    let (&first, mut d) = d.split_first()?;
    let mut len = first as usize;
    if first >= 0x80 {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 3 || d.len() < n {
            return None;
        }
        len = d[..n].iter().fold(0, |a, &b| a << 8 | b as usize);
        d = &d[n..];
    }
    (len <= d.len()).then(|| (tag, &d[..len], &d[len..]))
}

/// Whether everything inside constructed items adds up.
fn well_formed(mut d: &[u8], depth: u32) -> bool {
    while !d.is_empty() {
        let Some((tag, inner, rest)) = item(d) else { return false };
        if tag & 0x20 != 0 && (depth > 16 || !well_formed(inner, depth + 1)) {
            return false;
        }
        d = rest;
    }
    true
}

/// The shape of an X.509 certificate: the signed part, the signature's kind and the signature, and nothing more.
fn is_certificate(d: &[u8]) -> bool {
    let shape = || {
        let (0x30, body, []) = item(d)? else { return None };
        let (0x30, signed, rest) = item(body)? else { return None };
        let (0x30, _, rest) = item(rest)? else { return None };
        let (0x03, _, []) = item(rest)? else { return None };
        let mut fields = 0;
        let mut s = signed;
        while !s.is_empty() {
            s = item(s)?.2;
            fields += 1;
        }
        (fields >= 6).then_some(())
    };
    shape().is_some() && well_formed(d, 0)
}

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn unbase64(text: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits, mut pad) = (Vec::new(), 0u32, 0, false);
    for &c in text.iter().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            pad = true;
            continue;
        }
        if pad {
            return None;
        }
        acc = (acc << 6 | ABC.iter().position(|&a| a == c)? as u32) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn to_pem(der: &[u8]) -> String {
    let b = crate::debug::base64(der);
    let mut s = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in b.as_bytes().chunks(64) {
        s.push_str(&String::from_utf8_lossy(line));
        s.push('\n');
    }
    s.push_str("-----END CERTIFICATE-----\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![tag, 0x82, (body.len() >> 8) as u8, body.len() as u8];
        v.extend_from_slice(body);
        v
    }

    fn cert() -> Vec<u8> {
        let signed = tlv(0x30, &tlv(0x02, &[1]).repeat(6));
        tlv(0x30, &[signed, tlv(0x30, &tlv(0x06, &[42])), tlv(0x03, &[0; 100])].concat())
    }

    #[test]
    fn all_three_forms_come_out_as_the_same_pem() {
        let pem = to_pem(&cert());
        assert_eq!(read(&cert()), Ok(pem.clone()));
        assert_eq!(read(format!("Bag Attributes\r\n{}", pem.replace('\n', "\r\n")).as_bytes()), Ok(pem.clone()));
        let data = crate::debug::base64(&cert());
        let profile = format!("0\u{80}junk<?xml?><plist><dict><data>aGVsbG8=</data><data>\n\t{data}\n</data></dict></plist>\u{1}");
        assert_eq!(read(profile.as_bytes()), Ok(pem.clone()));
        assert_eq!(read(format!("{pem}{pem}").as_bytes()), Ok(format!("{pem}{pem}")));
    }

    #[test]
    fn anything_damaged_is_refused() {
        let pem = to_pem(&cert());
        let damaged: &[&[u8]] = &[b"", b"hello", &cert()[..50], &pem.as_bytes()[..pem.len() - 30], b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n", b"<plist></plist>", b"<plist><data>!!</data></plist>"];
        for d in damaged {
            assert_eq!(read(d), Err(CertError::Damaged), "{}", String::from_utf8_lossy(d));
        }
        let mut longer = cert();
        longer.push(0);
        assert_eq!(read(&longer), Err(CertError::Damaged));
        // one good block does not carry a broken one
        assert_eq!(read(format!("{pem}-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n").as_bytes()), Err(CertError::Damaged));
        assert_eq!(read(&vec![b' '; MAX_FILE + 1]), Err(CertError::TooLarge));
        assert_eq!(read(pem.repeat(MAX_CERTS + 1).as_bytes()), Err(CertError::Damaged));
    }

    #[test]
    fn only_certificate_names_are_offered() {
        assert!(is_cert_name("Uni-CA.PEM") && is_cert_name("eduroam-OS_X.mobileconfig"));
        assert!(!is_cert_name("._Uni-CA.pem") && !is_cert_name("key.p12") && !is_cert_name("pem"));
    }
}
