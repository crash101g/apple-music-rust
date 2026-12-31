//! What a sign-in that failed says to the listener, and what to do about it. The
//! page of the sign-in offers the web access right below.

use am_auth::AuthError;

use crate::lang::{fill, known};

pub(crate) fn explain(error: AuthError) -> String {
    match &error {
        AuthError::Unavailable(status) => fill(
            "Apple’s sign-in server isn’t working right now (error {0}). It’s not your password: try again in a few minutes, or use web access.",
            &[status],
        ),
        AuthError::Busy(code) => fill(
            "Apple can’t complete the sign-in right now (error {0}). Wait a minute and try again, or use web access.",
            &[code],
        ),
        AuthError::AccountLocked(reason) => fill(
            "Apple has locked this account. Unlock it at iforgot.apple.com, then sign in again. Apple says: {0}",
            &[reason],
        ),
        AuthError::Transport(reason) => fill(
            "Can’t reach Apple. Check the internet connection and any VPN, proxy or antivirus, then try again. ({0})",
            &[reason],
        ),
        _ => known(error.to_string()),
    }
}

/// [`explain`] for the registration of a new computer, before the account.
pub(crate) fn of_the_device(error: AuthError) -> String {
    match error {
        AuthError::Unavailable(_) | AuthError::Transport(_) => explain(error),
        _ => fill("device preparation failed: {0}", &[&error]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::tests::only_here;

    #[test]
    fn a_server_that_is_down_is_explained_in_every_language() {
        only_here(crate::lang::DEFAULT);
        let english = of_the_device(AuthError::Unavailable(503));
        assert!(english.contains("(error 503)"), "{english}");
        assert!(english.contains("web access"), "{english}");
        for language in crate::glass::LANGUAGES
            .iter()
            .filter(|language| !language.tag.starts_with("en"))
        {
            only_here(language.tag);
            for error in [
                AuthError::Unavailable(503),
                AuthError::Busy(-90010),
                AuthError::AccountLocked("Locked.".into()),
                AuthError::Transport("dns".into()),
            ] {
                let detail = match &error {
                    AuthError::Unavailable(_) => "503",
                    AuthError::Busy(_) => "-90010",
                    AuthError::AccountLocked(_) => "Locked.",
                    _ => "dns",
                };
                let text = explain(error);
                assert!(text.contains(detail), "{}: {text}", language.tag);
                let untranslated = [
                    "sign-in server",
                    "sign-in right",
                    "has locked",
                    "reach Apple",
                ];
                assert!(
                    !untranslated.iter().any(|words| text.contains(words)),
                    "{}: {text}",
                    language.tag
                );
            }
        }
    }

    #[test]
    fn a_wrong_password_is_still_a_wrong_password() {
        only_here("it");
        assert_ne!(
            explain(AuthError::BadCredentials),
            AuthError::BadCredentials.to_string()
        );
    }
}
