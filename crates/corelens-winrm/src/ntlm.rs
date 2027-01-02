//! NTLMv2 as WinRM uses it (MS-NLMP): the three messages of a login, and
//! the sealing of what is sent once it is made.
//!
//! Over plain HTTP a WinRM message is only ever sent sealed with the keys
//! of this login, so neither the script nor its answer crosses the network
//! in clear. A server that does not agree to 128-bit sealing is refused.
//!
//! Over HTTPS the login is bound to the connection it is made on
//! ([`Bound`]): the third message names the server's certificate and the
//! service asked for, inside the part the password proves, so that a login
//! captured by one server is of no use against another.

use hmac::{Hmac, Mac};
use md4::{Digest, Md4};
use md5::Md5;
use zeroize::Zeroizing;

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

const UNICODE: u32 = 0x0000_0001;
const REQUEST_TARGET: u32 = 0x0000_0004;
const SIGN: u32 = 0x0000_0010;
const SEAL: u32 = 0x0000_0020;
const NTLM: u32 = 0x0000_0200;
const ALWAYS_SIGN: u32 = 0x0000_8000;
const EXTENDED_SESSION: u32 = 0x0008_0000;
const TARGET_INFO: u32 = 0x0080_0000;
const VERSION: u32 = 0x0200_0000;
const BITS_128: u32 = 0x2000_0000;
const KEY_EXCHANGE: u32 = 0x4000_0000;
const BITS_56: u32 = 0x8000_0000;

const WANTED: u32 = UNICODE
    | REQUEST_TARGET
    | SIGN
    | SEAL
    | NTLM
    | ALWAYS_SIGN
    | EXTENDED_SESSION
    | TARGET_INFO
    | VERSION
    | BITS_128
    | KEY_EXCHANGE
    | BITS_56;

/// What the server has to agree to for its messages to be sealed.
const NEEDED: u32 = SIGN | SEAL | EXTENDED_SESSION | BITS_128 | KEY_EXCHANGE | UNICODE;

/// The version field: Windows 10, NTLM revision 15.
const OS_VERSION: [u8; 8] = [10, 0, 0x61, 0x4a, 0, 0, 0, 15];

const AV_EOL: u16 = 0;
const AV_FLAGS: u16 = 6;
const AV_TIMESTAMP: u16 = 7;
const AV_TARGET_NAME: u16 = 9;
const AV_CHANNEL_BINDINGS: u16 = 10;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NtlmError {
    #[error("the server's NTLM challenge could not be read: {0}")]
    Challenge(&'static str),
    #[error("the server does not agree to encrypt the session with 128-bit keys")]
    NoSealing,
    #[error("the server's login challenge names no time, so the login could not be protected against being passed on to another server, and was not sent")]
    NoTime,
    #[error("a message from the server failed its signature check")]
    BadSignature,
}

fn hmac_md5(key: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut mac = <Hmac<Md5> as Mac>::new_from_slice(key).expect("HMAC takes a key of any length");
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().into()
}

fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut h = Md5::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// RC4, which the protocol fixes; its state runs on from message to message.
struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    fn new(key: &[u8]) -> Rc4 {
        let mut s = [0u8; 256];
        for (i, b) in s.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, usize::from(j));
        }
        Rc4 { s, i: 0, j: 0 }
    }

    fn apply(&mut self, data: &[u8]) -> Vec<u8> {
        data.iter()
            .map(|b| {
                self.i = self.i.wrapping_add(1);
                self.j = self.j.wrapping_add(self.s[usize::from(self.i)]);
                self.s.swap(usize::from(self.i), usize::from(self.j));
                let t = self.s[usize::from(self.i)].wrapping_add(self.s[usize::from(self.j)]);
                b ^ self.s[usize::from(t)]
            })
            .collect()
    }
}

/// A login's name and domain. `DOMAIN\name` gives both; `name@domain` is
/// sent whole as the name, which is how Windows reads one.
pub fn split_name(login: &str) -> (String, String) {
    match login.split_once('\\') {
        Some((domain, name)) => (domain.to_string(), name.to_string()),
        None => (String::new(), login.to_string()),
    }
}

/// The first message.
pub fn negotiate() -> Vec<u8> {
    let mut m = Vec::with_capacity(40);
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&1u32.to_le_bytes());
    m.extend_from_slice(&WANTED.to_le_bytes());
    m.extend_from_slice(&[0; 16]);
    m.extend_from_slice(&OS_VERSION);
    m
}

struct Challenge {
    flags: u32,
    nonce: [u8; 8],
    info: Vec<(u16, Vec<u8>)>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn read_challenge(m: &[u8]) -> Result<Challenge, NtlmError> {
    let short = NtlmError::Challenge("it is too short");
    if m.get(..8) != Some(SIGNATURE.as_slice()) || u32_at(m, 8) != Some(2) {
        return Err(NtlmError::Challenge("it is not a challenge"));
    }
    let flags = u32_at(m, 20).ok_or(short.clone())?;
    let nonce = m
        .get(24..32)
        .and_then(|b| b.try_into().ok())
        .ok_or(short.clone())?;
    let len = usize::from(u16_at(m, 40).ok_or(short.clone())?);
    let off = u32_at(m, 44).ok_or(short.clone())? as usize;
    let end = off.checked_add(len).ok_or(short.clone())?;
    let mut raw = m.get(off..end).ok_or(short.clone())?;
    let mut info = Vec::new();
    while let (Some(id), Some(n)) = (u16_at(raw, 0), u16_at(raw, 2)) {
        if id == AV_EOL {
            break;
        }
        let n = usize::from(n);
        let value = raw.get(4..4 + n).ok_or(short.clone())?.to_vec();
        // The time goes into a field of eight bytes: a longer one would
        // write over what follows it, under the password's own proof.
        if id == AV_TIMESTAMP && n != 8 {
            return Err(NtlmError::Challenge("its time is not eight bytes"));
        }
        if info.iter().any(|(had, _)| *had == id) {
            return Err(NtlmError::Challenge("it says one thing twice"));
        }
        info.push((id, value));
        raw = &raw[4 + n..];
    }
    Ok(Challenge { flags, nonce, info })
}

/// What is random in a login, given so that a test can fix it.
pub struct Fresh {
    pub client_nonce: [u8; 8],
    pub session_key: Zeroizing<[u8; 16]>,
    /// 100-nanosecond steps since 1601, used where the server sends no time.
    pub time: u64,
}

impl Fresh {
    pub fn random() -> Fresh {
        let mut client_nonce = [0u8; 8];
        let mut session_key = Zeroizing::new([0u8; 16]);
        getrandom::getrandom(&mut client_nonce).expect("the system gives random bytes");
        getrandom::getrandom(&mut session_key[..]).expect("the system gives random bytes");
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let time = 116_444_736_000_000_000 + (unix.as_nanos() / 100) as u64;
        Fresh {
            client_nonce,
            session_key,
            time,
        }
    }
}

/// What a login is tied to (MS-NLMP 3.1.5.1.2:
/// the MsvAvChannelBindings and MsvAvTargetName pairs of the third message).
/// Built from the protocol's document, like the rest of this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// The MD5 of the channel bindings ([`bindings_hash`]); none where
    /// there is no TLS channel to bind to.
    pub channel: Option<[u8; 16]>,
    /// The service the login is meant for: `HTTP/<host>`.
    pub target: String,
}

/// The hash a login carries of the channel it is made on: the MD5 of a
/// `gss_channel_bindings_struct` that names no addresses and holds
/// `application_data` (RFC 5929's `tls-server-end-point:` and the hash of
/// the server's certificate).
pub fn bindings_hash(application_data: &[u8]) -> [u8; 16] {
    // Initiator and acceptor address types and lengths, all nought; then
    // the data's length and the data.
    md5(&[
        &[0u8; 16],
        &(application_data.len() as u32).to_le_bytes(),
        application_data,
    ])
}

fn ntowf(login: &str, password: &str) -> Zeroizing<[u8; 16]> {
    let (domain, name) = split_name(login);
    let mut h = Md4::new();
    h.update(Zeroizing::new(utf16(password)).as_slice());
    let hash: Zeroizing<[u8; 16]> = Zeroizing::new(h.finalize().into());
    Zeroizing::new(hmac_md5(
        &hash[..],
        &[&utf16(&(name.to_uppercase() + &domain))],
    ))
}

/// The third message, and the keys the session is sealed with.
///
/// It always carries its own integrity code, which a message does only
/// where the challenge names the time. A Windows server always names it, so
/// a challenge without one is refused: whoever took it out would be sent a
/// login that can be passed on to another server.
pub fn authenticate(
    first: &[u8],
    second: &[u8],
    login: &str,
    password: &str,
    fresh: &Fresh,
    bound: Option<&Bound>,
) -> Result<(Vec<u8>, Seal), NtlmError> {
    let challenge = read_challenge(second)?;
    if challenge.flags & NEEDED != NEEDED {
        return Err(NtlmError::NoSealing);
    }
    if !challenge.info.iter().any(|(id, _)| *id == AV_TIMESTAMP) {
        return Err(NtlmError::NoTime);
    }
    answered(first, second, login, password, fresh, bound)
}

/// [`authenticate`] for a challenge with or without the time, as the
/// protocol's own published sample is without it.
fn answered(
    first: &[u8],
    second: &[u8],
    login: &str,
    password: &str,
    fresh: &Fresh,
    bound: Option<&Bound>,
) -> Result<(Vec<u8>, Seal), NtlmError> {
    let challenge = read_challenge(second)?;
    let (domain, name) = split_name(login);
    let key = ntowf(login, password);

    let stamp = challenge
        .info
        .iter()
        .find(|(id, _)| *id == AV_TIMESTAMP)
        .map(|(_, v)| v.clone());
    // With the server's time in the challenge the message carries its own
    // integrity code, and says so.
    let coded = stamp.is_some();
    let mut info = Vec::new();
    let mut pair = |id: u16, v: &[u8]| {
        info.extend_from_slice(&id.to_le_bytes());
        info.extend_from_slice(&(v.len() as u16).to_le_bytes());
        info.extend_from_slice(v);
    };
    // The server's own pairs go back as they came. The three the client
    // writes are never taken from the server.
    for (id, v) in challenge
        .info
        .iter()
        .filter(|(id, _)| ![AV_FLAGS, AV_TARGET_NAME, AV_CHANNEL_BINDINGS].contains(id))
    {
        pair(*id, v);
    }
    if coded {
        pair(AV_FLAGS, &2u32.to_le_bytes());
    }
    if let Some(bound) = bound {
        if let Some(channel) = &bound.channel {
            pair(AV_CHANNEL_BINDINGS, channel);
        }
        pair(AV_TARGET_NAME, &utf16(&bound.target));
    }
    info.extend_from_slice(&[0; 4]);

    let mut blob = vec![1, 1, 0, 0, 0, 0, 0, 0];
    blob.extend_from_slice(&stamp.unwrap_or_else(|| fresh.time.to_le_bytes().to_vec()));
    blob.extend_from_slice(&fresh.client_nonce);
    blob.extend_from_slice(&[0; 4]);
    blob.extend_from_slice(&info);
    blob.extend_from_slice(&[0; 4]);

    let proof = hmac_md5(&key[..], &[&challenge.nonce, &blob]);
    let base = Zeroizing::new(hmac_md5(&key[..], &[&proof]));
    let mut nt = proof.to_vec();
    nt.extend_from_slice(&blob);
    let lm = if coded {
        vec![0u8; 24]
    } else {
        let mut lm = hmac_md5(&key[..], &[&challenge.nonce, &fresh.client_nonce]).to_vec();
        lm.extend_from_slice(&fresh.client_nonce);
        lm
    };
    let wrapped = Rc4::new(&base[..]).apply(&fresh.session_key[..]);

    const HEAD: usize = 88;
    let parts = [
        lm,
        nt,
        utf16(&domain),
        utf16(&name),
        Vec::new(), // the workstation's name, which is nobody's business
        wrapped,
    ];
    let mut m = Vec::new();
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&3u32.to_le_bytes());
    let mut at = HEAD;
    for p in &parts {
        let n = (p.len() as u16).to_le_bytes();
        m.extend_from_slice(&n);
        m.extend_from_slice(&n);
        m.extend_from_slice(&(at as u32).to_le_bytes());
        at += p.len();
    }
    m.extend_from_slice(&(challenge.flags & WANTED).to_le_bytes());
    m.extend_from_slice(&OS_VERSION);
    m.extend_from_slice(&[0; 16]);
    debug_assert_eq!(m.len(), HEAD);
    for p in &parts {
        m.extend_from_slice(p);
    }
    if coded {
        let code = hmac_md5(&fresh.session_key[..], &[first, second, &m]);
        m[72..88].copy_from_slice(&code);
    }
    Ok((m, Seal::new(&fresh.session_key[..])))
}

struct Way {
    sign: Zeroizing<[u8; 16]>,
    cipher: Rc4,
    seq: u32,
}

impl Way {
    fn new(session: &[u8], way: &str) -> Way {
        let key = |what: &str| {
            Zeroizing::new(md5(&[
                session,
                format!("session key to {way} {what} key magic constant\0").as_bytes(),
            ]))
        };
        Way {
            sign: key("signing"),
            cipher: Rc4::new(&key("sealing")[..]),
            seq: 0,
        }
    }

    fn signature(&mut self, plain: &[u8]) -> [u8; 16] {
        let seq = self.seq.to_le_bytes();
        let code = self
            .cipher
            .apply(&hmac_md5(&self.sign[..], &[&seq, plain])[..8]);
        self.seq = self.seq.wrapping_add(1);
        let mut s = [0u8; 16];
        s[0] = 1;
        s[4..12].copy_from_slice(&code);
        s[12..].copy_from_slice(&seq);
        s
    }
}

/// The two directions of a sealed session.
pub struct Seal {
    out: Way,
    back: Way,
}

impl Seal {
    fn new(session: &[u8]) -> Seal {
        Seal {
            out: Way::new(session, "client-to-server"),
            back: Way::new(session, "server-to-client"),
        }
    }

    /// The signature and the sealed bytes of a message to the server.
    pub fn seal(&mut self, plain: &[u8]) -> ([u8; 16], Vec<u8>) {
        let sealed = self.out.cipher.apply(plain);
        (self.out.signature(plain), sealed)
    }

    /// A message from the server, opened, once its signature holds.
    pub fn open(&mut self, signature: &[u8], sealed: &[u8]) -> Result<Vec<u8>, NtlmError> {
        let plain = self.back.cipher.apply(sealed);
        let expected = self.back.signature(&plain);
        if expected.as_slice() != signature {
            return Err(NtlmError::BadSignature);
        }
        Ok(plain)
    }
}

/// The server's end of a login, for the fake server the tests are run
/// against: the challenge it sends, and what the third message proves.
#[cfg(any(test, feature = "fake"))]
pub(crate) mod server {
    use super::*;

    /// A challenge that agrees to everything asked and names a domain, a
    /// computer and, as Windows does, the time.
    pub(crate) fn challenge(nonce: [u8; 8]) -> Vec<u8> {
        let mut info = Vec::new();
        let mut pair = |id: u16, v: &[u8]| {
            info.extend_from_slice(&id.to_le_bytes());
            info.extend_from_slice(&(v.len() as u16).to_le_bytes());
            info.extend_from_slice(v);
        };
        pair(2, &utf16("EXAMPLE"));
        pair(1, &utf16("SRV-TEST"));
        pair(AV_TIMESTAMP, &Fresh::random().time.to_le_bytes());
        pair(AV_EOL, &[]);
        let mut m = SIGNATURE.to_vec();
        m.extend_from_slice(&2u32.to_le_bytes());
        m.extend_from_slice(&[0; 8]);
        m.extend_from_slice(&WANTED.to_le_bytes());
        m.extend_from_slice(&nonce);
        m.extend_from_slice(&[0; 8]);
        let n = (info.len() as u16).to_le_bytes();
        m.extend_from_slice(&n);
        m.extend_from_slice(&n);
        m.extend_from_slice(&56u32.to_le_bytes());
        m.extend_from_slice(&OS_VERSION);
        m.extend_from_slice(&info);
        m
    }

    /// What a third message that proves the password carried.
    pub(crate) struct Proved {
        /// The session's keys, as the server holds them.
        pub seal: Seal,
        /// The channel bindings' hash, where the message names one.
        pub channel: Option<Vec<u8>>,
        /// The service the login was meant for, where it names one.
        pub target: Option<String>,
        /// Whether the message's integrity code holds; none where it
        /// carries no code.
        pub code_holds: Option<bool>,
    }

    /// The third message checked against the password; `None` where it
    /// does not prove it.
    pub(crate) fn prove(
        first: &[u8],
        second: &[u8],
        third: &[u8],
        nonce: [u8; 8],
        login: &str,
        password: &str,
    ) -> Option<Proved> {
        let part = |at: usize| {
            let n = usize::from(u16_at(third, at)?);
            let from = u32_at(third, at + 4)? as usize;
            third.get(from..from.checked_add(n)?)
        };
        if third.get(..8)? != SIGNATURE || u32_at(third, 8)? != 3 {
            return None;
        }
        let (_, name) = split_name(login);
        if part(36)? != utf16(&name) {
            return None;
        }
        let nt = part(20)?;
        let (proof, blob) = (nt.get(..16)?, nt.get(16..)?);
        let key = ntowf(login, password);
        if hmac_md5(&key[..], &[&nonce, blob])[..] != *proof {
            return None;
        }
        let base = hmac_md5(&key[..], &[proof]);
        let session = Rc4::new(&base).apply(part(52)?);

        let (mut channel, mut target, mut coded) = (None, None, false);
        let mut raw = blob.get(28..)?;
        while let (Some(id), Some(n)) = (u16_at(raw, 0), u16_at(raw, 2)) {
            let v = raw.get(4..4 + usize::from(n))?;
            match id {
                AV_EOL => break,
                AV_CHANNEL_BINDINGS => channel = Some(v.to_vec()),
                AV_TARGET_NAME => {
                    let units: Vec<u16> = v
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_le_bytes(*c))
                        .collect();
                    target = Some(String::from_utf16_lossy(&units));
                }
                AV_FLAGS => coded = u32_at(v, 0)? & 2 != 0,
                _ => {}
            }
            raw = &raw[4 + usize::from(n)..];
        }
        let code_holds = coded.then(|| {
            let mut blank = third.to_vec();
            blank[72..88].fill(0);
            third.get(72..88) == Some(&hmac_md5(&session, &[first, second, &blank])[..])
        });
        let seal = Seal::new(&session);
        Some(Proved {
            seal: Seal {
                out: seal.back,
                back: seal.out,
            },
            channel,
            target,
            code_holds,
        })
    }
}

/// The two ends of one sealed session.
#[cfg(test)]
pub(crate) fn pair(session: &[u8]) -> (Seal, Seal) {
    let (here, there) = (Seal::new(session), Seal::new(session));
    let there = Seal {
        out: there.back,
        back: there.out,
    };
    (here, there)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    // The published sample of the protocol's own document (MS-NLMP 4.2):
    // user "User", domain "Domain", password "Password".
    const LOGIN: &str = "Domain\\User";
    const WORD: &str = "Password";

    fn sample_challenge(info: &[u8], flags: u32) -> Vec<u8> {
        let mut m = SIGNATURE.to_vec();
        m.extend_from_slice(&2u32.to_le_bytes());
        m.extend_from_slice(&[0; 8]);
        m.extend_from_slice(&flags.to_le_bytes());
        m.extend_from_slice(&hex("0123456789abcdef"));
        m.extend_from_slice(&[0; 8]);
        let n = (info.len() as u16).to_le_bytes();
        m.extend_from_slice(&n);
        m.extend_from_slice(&n);
        m.extend_from_slice(&56u32.to_le_bytes());
        m.extend_from_slice(&OS_VERSION);
        m.extend_from_slice(info);
        m
    }

    fn sample_info() -> Vec<u8> {
        let mut info = Vec::new();
        for (id, v) in [(2u16, "Domain"), (1, "Server")] {
            let v = utf16(v);
            info.extend_from_slice(&id.to_le_bytes());
            info.extend_from_slice(&(v.len() as u16).to_le_bytes());
            info.extend_from_slice(&v);
        }
        info.extend_from_slice(&[0; 4]);
        info
    }

    fn sample_fresh() -> Fresh {
        Fresh {
            client_nonce: [0xaa; 8],
            session_key: Zeroizing::new([0x55; 16]),
            time: 0,
        }
    }

    #[test]
    fn the_key_of_a_password_is_the_published_one() {
        assert_eq!(
            ntowf(LOGIN, WORD).to_vec(),
            hex("0c868a403bfd7a93a3001ef22ef02e3f")
        );
    }

    #[test]
    fn the_answer_to_the_published_challenge_is_the_published_one() {
        let second = sample_challenge(&sample_info(), WANTED);
        let (m, _) = answered(&negotiate(), &second, LOGIN, WORD, &sample_fresh(), None).unwrap();
        let at = |i: usize| {
            let n = usize::from(u16_at(&m, i).unwrap());
            let o = u32_at(&m, i + 4).unwrap() as usize;
            m[o..o + n].to_vec()
        };
        assert_eq!(
            at(12),
            hex("86c35097ac9cec102554764a57cccc19 aaaaaaaaaaaaaaaa")
        );
        assert_eq!(at(20)[..16], hex("68cd0ab851e51c96aabc927bebef6a1c"));
        assert_eq!(at(52), hex("c5dad2544fc9799094ce1ce90bc9d03e"));
        assert_eq!(at(28), utf16("Domain"));
        assert_eq!(at(36), utf16("User"));
    }

    #[test]
    fn sealing_gives_the_published_bytes() {
        let mut s = Seal::new(&[0x55; 16]);
        let (signature, sealed) = s.seal(&utf16("Plaintext"));
        assert_eq!(sealed, hex("54e50165bf1936dc996020c1811b0f06fb5f"));
        assert_eq!(signature.to_vec(), hex("010000007fb38ec5c55d497600000000"));
    }

    #[test]
    fn a_server_that_does_not_seal_is_refused() {
        let second = sample_challenge(&sample_info(), WANTED & !SEAL);
        assert_eq!(
            authenticate(&negotiate(), &second, LOGIN, WORD, &sample_fresh(), None).err(),
            Some(NtlmError::NoSealing)
        );
    }

    #[test]
    fn a_message_changed_on_the_way_is_refused() {
        let (mut here, mut there) = pair(&[7; 16]);
        let (sig, mut sealed) = here.seal(b"<ok/>");
        assert_eq!(there.open(&sig, &sealed).unwrap(), b"<ok/>");
        let (sig2, _) = here.seal(b"<ok/>");
        sealed[1] ^= 1;
        assert_eq!(there.open(&sig2, &sealed), Err(NtlmError::BadSignature));
    }

    #[test]
    fn the_channel_bindings_hash_is_md5_over_the_empty_addresses_and_the_data() {
        // Five 32-bit fields: no initiator, no acceptor, then the length.
        let data = b"tls-server-end-point:0123";
        let mut whole = vec![0u8; 16];
        whole.extend_from_slice(&(data.len() as u32).to_le_bytes());
        whole.extend_from_slice(data);
        assert_eq!(bindings_hash(data), md5(&[&whole]));
        assert_ne!(
            bindings_hash(data),
            bindings_hash(b"tls-server-end-point:0124")
        );
    }

    #[test]
    fn a_bound_login_names_the_channel_and_the_service_under_the_passwords_proof() {
        let nonce = [9u8; 8];
        let (first, second) = (negotiate(), server::challenge(nonce));
        let channel = bindings_hash(b"tls-server-end-point:example");
        let bound = Bound {
            channel: Some(channel),
            target: "HTTP/srv.example.test".into(),
        };
        let (third, _) =
            authenticate(&first, &second, LOGIN, WORD, &sample_fresh(), Some(&bound)).unwrap();
        let proved = server::prove(&first, &second, &third, nonce, LOGIN, WORD).unwrap();
        assert_eq!(proved.channel.as_deref(), Some(&channel[..]));
        assert_eq!(proved.target.as_deref(), Some("HTTP/srv.example.test"));
        assert_eq!(proved.code_holds, Some(true));

        // The binding is inside what the password proves: changed on the
        // way, the proof no longer holds.
        let at = third.windows(16).position(|w| w == channel).unwrap();
        let mut moved = third.clone();
        moved[at] ^= 1;
        assert!(server::prove(&first, &second, &moved, nonce, LOGIN, WORD).is_none());
        // And a wrong password proves nothing.
        assert!(server::prove(&first, &second, &third, nonce, LOGIN, "not-the-password").is_none());

        // Without TLS the service is named all the same.
        let named = Bound {
            channel: None,
            target: "HTTP/srv.example.test".into(),
        };
        let (http, _) =
            authenticate(&first, &second, LOGIN, WORD, &sample_fresh(), Some(&named)).unwrap();
        let proved = server::prove(&first, &second, &http, nonce, LOGIN, WORD).unwrap();
        assert_eq!(proved.channel, None);
        assert_eq!(proved.target.as_deref(), Some("HTTP/srv.example.test"));
        assert_eq!(proved.code_holds, Some(true));

        // Told nothing to bind to, nothing is named.
        let (plain, _) = authenticate(&first, &second, LOGIN, WORD, &sample_fresh(), None).unwrap();
        let proved = server::prove(&first, &second, &plain, nonce, LOGIN, WORD).unwrap();
        assert_eq!((proved.channel, proved.target), (None, None));
    }

    #[test]
    fn a_server_cannot_write_the_clients_own_pairs() {
        // A challenge that itself carries a channel binding and a target.
        let mut info = Vec::new();
        for (id, v) in [
            (AV_CHANNEL_BINDINGS, vec![7u8; 16]),
            (AV_TARGET_NAME, utf16("HTTP/other")),
        ] {
            info.extend_from_slice(&id.to_le_bytes());
            info.extend_from_slice(&(v.len() as u16).to_le_bytes());
            info.extend_from_slice(&v);
        }
        info.extend_from_slice(&[0; 4]);
        let second = sample_challenge(&info, WANTED);
        let (third, _) =
            answered(&negotiate(), &second, LOGIN, WORD, &sample_fresh(), None).unwrap();
        assert!(!third.windows(16).any(|w| w == [7u8; 16]));
        assert!(!third
            .windows(utf16("HTTP/other").len())
            .any(|w| w == utf16("HTTP/other")));
    }

    /// A time longer than its field would write the pairs after it, and one
    /// that is not there would leave the message without its code.
    #[test]
    fn a_challenge_that_would_unprotect_the_login_is_refused() {
        let with = |pairs: &[(u16, Vec<u8>)]| {
            let mut info = Vec::new();
            for (id, v) in pairs {
                info.extend_from_slice(&id.to_le_bytes());
                info.extend_from_slice(&(v.len() as u16).to_le_bytes());
                info.extend_from_slice(v);
            }
            info.extend_from_slice(&[0; 4]);
            let second = sample_challenge(&info, WANTED);
            authenticate(&negotiate(), &second, LOGIN, WORD, &sample_fresh(), None)
                .map(|_| ())
                .err()
        };
        assert_eq!(with(&[(AV_TIMESTAMP, vec![1; 8])]), None);
        for n in [0, 7, 9, 64] {
            let refused = with(&[(AV_TIMESTAMP, vec![1; n])]);
            assert!(matches!(refused, Some(NtlmError::Challenge(_))), "{n}");
        }
        let twice = (AV_TIMESTAMP, vec![1; 8]);
        assert!(matches!(
            with(&[twice.clone(), twice]),
            Some(NtlmError::Challenge(_))
        ));
        assert_eq!(with(&[(2, utf16("Domain"))]), Some(NtlmError::NoTime));
    }

    #[test]
    fn a_challenge_cut_short_is_an_error_and_not_a_panic() {
        let whole = sample_challenge(&sample_info(), WANTED);
        for n in 0..whole.len() {
            let _ = authenticate(
                &negotiate(),
                &whole[..n],
                LOGIN,
                WORD,
                &sample_fresh(),
                None,
            );
        }
    }
}
