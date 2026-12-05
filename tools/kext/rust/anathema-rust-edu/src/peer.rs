//! A made-up station at 10.9.9.2 on the other end of the edu interface, so the receive path carries real traffic:
//! it answers ARP for its own address, ICMP echo, and DHCP (offers 10.9.9.1/24 with itself as router).
use alloc::vec::Vec;

pub const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0xed, 0x00, 0x02];
pub const IP: [u8; 4] = [10, 9, 9, 2];
pub const OFFER: [u8; 4] = [10, 9, 9, 1];

fn checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|w| u32::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)])))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// The answer to one transmitted frame, if the peer has one.
pub fn answer(frame: &[u8]) -> Option<Vec<u8>> {
    match frame.get(12..14)? {
        [0x08, 0x06] => arp(frame),
        [0x08, 0x00] => {
            let ihl = usize::from(frame.get(14)? & 0xf) * 4;
            let ip = frame.get(14..14 + ihl)?;
            match ip[9] {
                1 if ip[16..20] == IP => echo(frame, ihl),
                17 if frame.get(14 + ihl + 2..14 + ihl + 4)? == [0, 67] => {
                    dhcp(frame.get(14 + ihl + 8..)?)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn arp(frame: &[u8]) -> Option<Vec<u8>> {
    // a request for the peer's address only: answering the client's probe for its own lease would be a conflict
    if frame.len() < 42 || frame[20..22] != [0, 1] || frame[38..42] != IP {
        return None;
    }
    let mut reply = alloc::vec![0u8; 60];
    reply[..6].copy_from_slice(&frame[6..12]);
    reply[6..12].copy_from_slice(&MAC);
    reply[12..20].copy_from_slice(&frame[12..20]);
    reply[20..22].copy_from_slice(&[0, 2]);
    reply[22..28].copy_from_slice(&MAC);
    reply[28..32].copy_from_slice(&IP);
    reply[32..42].copy_from_slice(&frame[22..32]);
    Some(reply)
}

fn echo(frame: &[u8], ihl: usize) -> Option<Vec<u8>> {
    let icmp = 14 + ihl;
    if *frame.get(icmp)? != 8 {
        return None;
    }
    let mut reply = frame.to_vec();
    reply[..6].copy_from_slice(&frame[6..12]);
    reply[6..12].copy_from_slice(&MAC);
    // swapping source and destination leaves the IP header checksum as it is
    reply[14 + 12..14 + 16].copy_from_slice(&frame[14 + 16..14 + 20]);
    reply[14 + 16..14 + 20].copy_from_slice(&frame[14 + 12..14 + 16]);
    reply[icmp] = 0;
    reply[icmp + 2..icmp + 4].fill(0);
    let sum = checksum(&reply[icmp..]);
    reply[icmp + 2..icmp + 4].copy_from_slice(&sum.to_be_bytes());
    Some(reply)
}

fn dhcp(bootp: &[u8]) -> Option<Vec<u8>> {
    if bootp.len() < 240 || bootp[0] != 1 || bootp[236..240] != [99, 130, 83, 99] {
        return None;
    }
    let mut kind = None;
    let mut options = &bootp[240..];
    while let [code, rest @ ..] = options {
        match code {
            0 => options = rest,
            255 => break,
            _ => {
                let (&len, rest) = rest.split_first()?;
                let value = rest.get(..usize::from(len))?;
                if *code == 53 {
                    kind = value.first().copied();
                }
                options = &rest[usize::from(len)..];
            }
        }
    }
    let answer = match kind? {
        1 => 2, // DISCOVER -> OFFER
        3 => 5, // REQUEST -> ACK
        _ => return None,
    };
    let mut reply = Vec::with_capacity(14 + 20 + 8 + 300);
    reply.extend_from_slice(&bootp[28..34]); // chaddr
    reply.extend_from_slice(&MAC);
    reply.extend_from_slice(&[0x08, 0x00]);
    let ip = reply.len();
    reply.extend_from_slice(&[0x45, 0, 0, 0, 0, 0, 0, 0, 64, 17, 0, 0]);
    reply.extend_from_slice(&IP);
    reply.extend_from_slice(&[255; 4]);
    let udp = reply.len();
    reply.extend_from_slice(&[0, 67, 0, 68, 0, 0, 0, 0]);
    let body = reply.len();
    reply.extend_from_slice(&[2, 1, 6, 0]);
    reply.extend_from_slice(&bootp[4..12]); // xid, secs, flags
    reply.extend_from_slice(&[0; 4]);
    reply.extend_from_slice(&OFFER);
    reply.extend_from_slice(&IP);
    reply.extend_from_slice(&[0; 4]);
    reply.extend_from_slice(&bootp[28..44]); // chaddr
    reply.extend_from_slice(&[0; 192]);
    reply.extend_from_slice(&[99, 130, 83, 99, 53, 1, answer, 54, 4]);
    reply.extend_from_slice(&IP);
    reply.extend_from_slice(&[51, 4, 0, 0, 0x0e, 0x10, 1, 4, 255, 255, 255, 0, 3, 4]);
    reply.extend_from_slice(&IP);
    reply.push(255);
    while reply.len() - body < 300 {
        reply.push(0);
    }
    let total = (reply.len() - ip) as u16;
    reply[ip + 2..ip + 4].copy_from_slice(&total.to_be_bytes());
    let sum = checksum(&reply[ip..ip + 20]);
    reply[ip + 10..ip + 12].copy_from_slice(&sum.to_be_bytes());
    let length = (reply.len() - udp) as u16;
    reply[udp + 4..udp + 6].copy_from_slice(&length.to_be_bytes());
    Some(reply)
}
