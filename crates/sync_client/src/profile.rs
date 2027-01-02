use serde::Deserialize;
use sync::wire::{Profile, Usage};
use url::form_urlencoded;

use crate::{
    Client, Error, Method, Result,
    client::{Call, parse_json, read_up_to},
};
use secrets::Secret;

const PROFILE: &str = "/account/v1/me/";
const PAGE: &str = "/account";
/// The server makes every photo small.
const MAX_PHOTO: u64 = 5 * 1024 * 1024;

/// Each answer with a profile also renews the name and the email of the session.
impl Client {
    /// The page of the server where the signed-in person changes the account. The address counts for
    /// a minute, once, and opens the account, so it goes into no log.
    pub fn account_page(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Answer {
            code: Secret,
        }
        let page = self.page()?;
        let call = Call::new(Method::Post, "/account/v1/page-link");
        let answer: Answer = parse_json(&self.read(call)?)?;
        Ok(format!("{page}#code={}", answer.code.expose()))
    }

    /// Where someone who forgot the password sets a new one, with the email of the account filled in.
    pub fn forgotten_password_page(&self) -> Result<String> {
        let page = self.page()?;
        Ok(match self.account()? {
            Some(account) => {
                let email: String =
                    form_urlencoded::byte_serialize(account.email.as_bytes()).collect();
                format!("{page}#forgot={email}")
            }
            None => format!("{page}#forgot"),
        })
    }

    fn page(&self) -> Result<String> {
        match self.capabilities()?.account_page {
            true => Ok(format!("{}{PAGE}", self.server())),
            false => Err(Error::ServerTooOld),
        }
    }

    pub fn profile(&self) -> Result<Profile> {
        self.ask_profile(Call::new(Method::Get, PROFILE))
    }

    /// The JPEG file of the photo in a profile, which everyone may read.
    pub fn photo(&self, path: &str) -> Result<Vec<u8>> {
        let answer = self.send(&Call::new(Method::Get, path).without_session())?;
        Ok(read_up_to(answer.body, MAX_PHOTO)?)
    }

    /// Sends the link that confirms the email of the account once more.
    pub fn confirm_email_again(&self) -> Result<()> {
        self.run(Call::new(Method::Post, "/account/v1/me/email/verification").repeatable())
    }

    /// The plan of the account and how much of it is used. Nothing on a server without plans.
    pub fn usage(&self) -> Result<Option<Usage>> {
        match self.read(Call::new(Method::Get, "/subscription/v1/usage")) {
            Err(error) if error.is_unknown_request() => Ok(None),
            usage => Ok(Some(Usage::parse(&usage?)?)),
        }
    }

    fn ask_profile(&self, call: Call) -> Result<Profile> {
        let profile = Profile::parse(&self.read(call)?)?;
        let kept = self.exclusively(|| self.keep_profile(&profile));
        if let Err(error) = kept {
            log::warn!("the new name or email is not in the keychain: {error}");
        }
        Ok(profile)
    }

    fn keep_profile(&self, profile: &Profile) -> Result<()> {
        let name = Some(profile.display_name.clone()).filter(|name| !name.is_empty());
        let is_other = self.with_stored(|stored| {
            stored.session.as_ref().is_some_and(|session| {
                session.user_id == profile.id
                    && (session.email != profile.email || session.display_name != name)
            })
        })?;
        if !is_other {
            return Ok(());
        }
        self.update_stored(|stored| {
            if let Some(session) = &mut stored.session {
                session.email.clone_from(&profile.email);
                session.display_name = name;
            }
        })
    }
}

/// The kind of a picture that the server takes for a photo.
pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => Some("image/webp"),
        _ => None,
    }
}
