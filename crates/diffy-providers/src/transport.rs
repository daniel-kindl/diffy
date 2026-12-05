//! The HTTP calls that the rules need, behind a trait. The rules are tested
//! with a fake; `diffy-remote` has the real transport.

pub struct Response {
    pub status: u16,
    pub body: String,
}

/// An HTTP GET with the token. HTTPS checks the certificate against the OS
/// trust store, and an implementation has no option to skip the check. An
/// error string must not contain the token.
pub trait Transport {
    fn get(&self, url: &str, token: &str) -> Result<Response, String>;

    /// A GET with the token and these headers in place of
    /// `Accept: application/json`. The default cannot send: a call that
    /// needs its headers must not go out without them.
    fn get_with_headers(
        &self,
        _url: &str,
        _token: &str,
        _headers: &[(&str, &str)],
    ) -> Result<Response, String> {
        Err("this transport cannot send these headers".into())
    }

    /// An HTTP POST of a JSON body with the token: a write to the server. The
    /// default cannot send, so a transport that only reads (a test fake, or
    /// code that was never given the right to write) cannot publish by chance.
    fn post_json(&self, _url: &str, _token: &str, _body: &str) -> Result<Response, String> {
        Err("this transport cannot write to a server".into())
    }

    /// A POST of a JSON body with the token and these headers in place of
    /// `Accept: application/json`. The default cannot send, as
    /// [`Transport::get_with_headers`]: a write that needs its headers must
    /// not go out without them, and a transport that only reads cannot write.
    fn post_json_with_headers(
        &self,
        _url: &str,
        _token: &str,
        _body: &str,
        _headers: &[(&str, &str)],
    ) -> Result<Response, String> {
        Err("this transport cannot send these headers".into())
    }

    /// An HTTP POST of form fields with no token, that asks for JSON. The
    /// GitHub device flow uses it. An error string must not contain a field
    /// value. The default cannot send.
    fn post_form(&self, _url: &str, _fields: &[(&str, &str)]) -> Result<Response, String> {
        Err("this transport cannot send a form".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ReadOnly;

    impl Transport for ReadOnly {
        fn get(&self, _: &str, token: &str) -> Result<Response, String> {
            Ok(Response {
                status: 200,
                body: token.len().to_string(),
            })
        }
    }

    #[test]
    fn the_defaults_never_send_and_never_drop_headers() {
        let r = ReadOnly.get("u", "tok").unwrap();
        assert_eq!((r.status, r.body.as_str()), (200, "3"));
        // A GET that must carry headers is refused, not sent without them.
        assert!(
            ReadOnly
                .get_with_headers("u", "tok", &[("Accept", "x")])
                .is_err()
        );
        assert!(ReadOnly.post_form("u", &[("a", "b")]).is_err());
        assert!(ReadOnly.post_json("u", "t", "{}").is_err());
    }

    /// A transport that writes JSON, but has no way to send other headers.
    struct PlainWriter;

    impl Transport for PlainWriter {
        fn get(&self, _: &str, _: &str) -> Result<Response, String> {
            Err("no".into())
        }
        fn post_json(&self, _: &str, _: &str, _: &str) -> Result<Response, String> {
            Ok(Response {
                status: 200,
                body: "sent".into(),
            })
        }
    }

    #[test]
    fn a_post_with_headers_is_refused_by_default_and_a_read_only_fake_cannot_send() {
        let headers = [("Accept", "application/vnd.github+json")];
        assert!(
            ReadOnly
                .post_json_with_headers("u", "t", "{}", &headers)
                .is_err()
        );
        // A POST that must carry its headers does not go out without them,
        // also when the transport can write plain JSON.
        assert!(PlainWriter.post_json("u", "t", "{}").is_ok());
        assert!(
            PlainWriter
                .post_json_with_headers("u", "t", "{}", &headers)
                .is_err()
        );
    }
}
