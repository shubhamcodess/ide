//! Signing in as a GitHub App: a note signed with the App's own key is
//! exchanged for a token that lasts an hour.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use core_secrets::Secret;
use ring::{rand::SystemRandom, signature};
use serde_json::{Value, json};

use crate::{Client, HostError, now};

/// A token of an installation.
#[derive(Debug, Clone)]
pub struct Minted {
    /// The token, for an hour.
    pub token: Secret,
    /// When it ends, as GitHub writes it.
    pub expires: String,
    /// What it may do: `{"contents": "write", …}`.
    pub permissions: Value,
}

/// Reads the key file GitHub gives out (PKCS#1) or one converted to PKCS#8.
///
/// # Errors
/// In words: not a private key, or of another kind.
pub fn read_key(pem: &str) -> Result<signature::RsaKeyPair, String> {
    let body = |name: &str| {
        let (begin, end) = (
            format!("-----BEGIN {name}-----"),
            format!("-----END {name}-----"),
        );
        let text = pem.split_once(&begin)?.1.split_once(&end)?.0;
        STANDARD
            .decode(text.split_whitespace().collect::<String>())
            .ok()
    };
    let bad = |_| "this private key cannot be used (RSA, 2048 bits or more)".to_owned();
    if let Some(der) = body("RSA PRIVATE KEY") {
        signature::RsaKeyPair::from_der(&der).map_err(bad)
    } else if let Some(der) = body("PRIVATE KEY") {
        signature::RsaKeyPair::from_pkcs8(&der).map_err(bad)
    } else {
        Err("this is not a private key file of a GitHub App (.pem)".to_owned())
    }
}

/// The signed note that says "this is App `app_id`", for nine minutes.
///
/// # Errors
/// As [`read_key`].
pub fn note(app_id: &str, pem: &Secret, at: u64) -> Result<Secret, String> {
    let key = read_key(pem.expose())?;
    let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
    // A minute back, for clocks that differ.
    let text = format!(
        "{}.{}",
        part(json!({ "alg": "RS256", "typ": "JWT" })),
        part(json!({ "iat": at.saturating_sub(60), "exp": at + 540, "iss": app_id }))
    );
    let mut sig = vec![0; key.public().modulus_len()];
    key.sign(
        &signature::RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        text.as_bytes(),
        &mut sig,
    )
    .map_err(|_| "the App's key could not sign".to_owned())?;
    Ok(Secret::new(format!(
        "{text}.{}",
        URL_SAFE_NO_PAD.encode(sig)
    )))
}

fn wrong(message: String) -> HostError {
    HostError::Refused {
        status: 401,
        message,
        sso: None,
        accepted: None,
    }
}

/// The installations of an App: `(id, account)`.
///
/// # Errors
/// [`HostError`].
pub fn installations(
    api: &str,
    app_id: &str,
    pem: &Secret,
) -> Result<Vec<(u64, String)>, HostError> {
    let c = Client::new(api, "", note(app_id, pem, now()).map_err(wrong)?)?;
    let a = c.get("app/installations?per_page=100")?;
    Ok(a.body
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some((
                i["id"].as_u64()?,
                i["account"]["login"].as_str()?.to_owned(),
            ))
        })
        .collect())
}

/// A fresh token of an installation.
///
/// # Errors
/// [`HostError`].
pub fn mint(api: &str, app_id: &str, installation: u64, pem: &Secret) -> Result<Minted, HostError> {
    let c = Client::new(api, "", note(app_id, pem, now()).map_err(wrong)?)?;
    let a = c.post(
        &format!("app/installations/{installation}/access_tokens"),
        &json!({}),
    )?;
    match (a.body["token"].as_str(), a.body["expires_at"].as_str()) {
        (Some(t), Some(e)) => Ok(Minted {
            token: Secret::new(t),
            expires: e.to_owned(),
            permissions: a.body["permissions"].clone(),
        }),
        _ => Err(HostError::Decode {
            host: crate::server_of(api),
            message: "no token in the answer".to_owned(),
        }),
    }
}
