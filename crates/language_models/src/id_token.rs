use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64ct::{Base64UrlUnpadded, Encoding};
use serde::{Deserialize, de::DeserializeOwned};

/// How far the clock of this computer may be wrong.
const CLOCK_ERROR: Duration = Duration::from_secs(300);

/// Who signed in, once the token was checked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub subject: String,
    pub email: Option<String>,
}

/// What the token has to say.
pub(crate) struct Expected<'a> {
    pub issuer: &'a str,
    pub client: &'a str,
    pub nonce: &'a str,
}

/// The public keys of who signs the tokens.
#[derive(Deserialize)]
pub(crate) struct Keys {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    #[serde(default)]
    kid: String,
    #[serde(default)]
    kty: String,
    #[serde(default)]
    n: String,
    #[serde(default)]
    e: String,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    sub: String,
    exp: f64,
    nonce: Option<String>,
    email: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

fn bytes(text: &str) -> Option<Vec<u8>> {
    Base64UrlUnpadded::decode_vec(text.trim_end_matches('=')).ok()
}

fn json<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_slice(&bytes(text)?).ok()
}

impl Keys {
    /// Nothing when anything about the token is not as it should be.
    pub fn check(&self, token: &str, expected: &Expected<'_>, now: SystemTime) -> Option<Identity> {
        let (signed, signature) = token.rsplit_once('.')?;
        let (header, claims) = signed.split_once('.')?;
        let header: Header = json(header)?;
        if header.alg != "RS256" {
            return None;
        }
        let mut keys = self.keys.iter();
        let key = keys.find(|key| key.kid == header.kid && key.kty == "RSA")?;
        let (n, e) = (bytes(&key.n)?, bytes(&key.e)?);
        RsaPublicKeyComponents { n, e }
            .verify(
                &RSA_PKCS1_2048_8192_SHA256,
                signed.as_bytes(),
                &bytes(signature)?,
            )
            .ok()?;
        let claims: Claims = json(claims)?;
        let is_for_us = match &claims.aud {
            Audience::One(client) => client == expected.client,
            Audience::Many(clients) => clients.iter().eq([expected.client]),
        };
        let now = now.duration_since(UNIX_EPOCH).ok()?;
        let is_good = claims.iss == expected.issuer
            && is_for_us
            && claims.nonce.as_deref() == Some(expected.nonce)
            && claims.exp + CLOCK_ERROR.as_secs_f64() > now.as_secs_f64();
        is_good.then_some(Identity {
            subject: claims.sub,
            email: claims.email,
        })
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::{
        rand::SystemRandom,
        rsa::KeySize,
        signature::{KeyPair, RSA_PKCS1_SHA256, RsaKeyPair},
    };
    use serde_json::{Value, json};

    use super::*;

    fn token(pair: &RsaKeyPair, header: &Value, claims: &Value) -> String {
        let part = |value: &Value| Base64UrlUnpadded::encode_string(value.to_string().as_bytes());
        let signed = format!("{}.{}", part(header), part(claims));
        let mut signature = vec![0; pair.public_modulus_len()];
        let random = SystemRandom::new();
        pair.sign(
            &RSA_PKCS1_SHA256,
            &random,
            signed.as_bytes(),
            &mut signature,
        )
        .unwrap();
        format!("{signed}.{}", Base64UrlUnpadded::encode_string(&signature))
    }

    #[test]
    fn a_token_is_only_good_when_all_of_it_is() {
        let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        // The DER of a key of 2,048 bits, whose numbers are always at the same places.
        let public = pair.public_key().as_ref();
        let number = Base64UrlUnpadded::encode_string;
        let keys: Keys = serde_json::from_value(json!({ "keys": [{
            "kid": "k1", "kty": "RSA",
            "n": number(&public[9..265]),
            "e": number(&public[267..]),
        }] }))
        .unwrap();
        let now = SystemTime::now();
        let seconds = now.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let expected = Expected {
            issuer: "https://auth.invalid",
            client: "client",
            nonce: "nonce",
        };
        let header = json!({ "alg": "RS256", "kid": "k1" });
        let claims = json!({
            "iss": "https://auth.invalid", "aud": "client", "sub": "lia", "nonce": "nonce",
            "exp": seconds + 60, "email": "lia@example.org",
        });
        let check = |token: &str| keys.check(token, &expected, now);
        let good = token(&pair, &header, &claims);
        let lia = Identity {
            subject: "lia".to_owned(),
            email: Some("lia@example.org".to_owned()),
        };
        assert_eq!(check(&good), Some(lia));

        for (claim, wrong) in [
            ("iss", json!("https://other.invalid")),
            ("aud", json!("other")),
            ("aud", json!(["client", "other"])),
            ("nonce", json!("other")),
            ("exp", json!(seconds - 3600)),
        ] {
            let mut claims = claims.clone();
            claims[claim] = wrong;
            assert_eq!(check(&token(&pair, &header, &claims)), None, "{claim}");
        }
        for header in [
            json!({ "alg": "none", "kid": "k1" }),
            json!({ "alg": "RS256", "kid": "k2" }),
        ] {
            assert_eq!(check(&token(&pair, &header, &claims)), None);
        }
        let other = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        assert_eq!(check(&token(&other, &header, &claims)), None);
    }
}
