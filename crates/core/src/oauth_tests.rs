use super::*;

/// Fills every byte with the same value.
struct Fixed(u8);

impl Random for Fixed {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(self.0);
    }
}

#[test]
fn pkce_matches_the_example_of_rfc_7636_appendix_b() {
    let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
    assert_eq!(
        pkce.challenge,
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    // The verifier of the appendix comes from these 32 bytes.
    let bytes = [
        116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37,
        77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
    ];
    assert_eq!(
        base64url(&bytes),
        "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
    );
}

#[test]
fn a_new_verifier_has_43_characters_and_its_own_challenge() {
    let pkce = Pkce::new(&Fixed(0xfb));
    assert_eq!(pkce.verifier.len(), 43);
    assert!(
        pkce.verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_eq!(pkce.challenge, challenge_s256(&pkce.verifier));
    // The Debug output holds neither value.
    let shown = format!("{pkce:?}");
    assert!(!shown.contains(&pkce.verifier) && !shown.contains(&pkce.challenge));
}

#[test]
fn state_is_128_bits_of_base64url() {
    let state = new_state(&Fixed(0xff));
    assert_eq!(state, "_____________________w");
    assert_eq!(base64url_decode(&state).unwrap(), vec![0xff; 16]);
    assert_eq!(base64url_decode("ab+c"), None);
    assert_eq!(base64url_decode("YQ=="), Some(b"a".to_vec()));
}

#[test]
fn the_authorization_address_encodes_every_parameter() {
    let url = authorization_url(&AuthorizationRequest {
        endpoint: "https://login.example.test/common/oauth2/v2.0/authorize",
        client_id: "00000000-0000-0000-0000-000000000000",
        redirect_uri: "http://localhost:49152",
        scopes: &[
            "offline_access",
            "https://mail.example.test/IMAP.AccessAsUser.All",
        ],
        state: "s-1_~.",
        challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        login_hint: Some("Ana+test@example.test"),
        extra: &[("response_mode", "query")],
    });
    assert_eq!(
        url,
        "https://login.example.test/common/oauth2/v2.0/authorize?\
         client_id=00000000-0000-0000-0000-000000000000&response_type=code\
         &redirect_uri=http%3A%2F%2Flocalhost%3A49152&response_mode=query\
         &scope=offline_access%20https%3A%2F%2Fmail.example.test%2FIMAP.AccessAsUser.All\
         &state=s-1_~.&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM\
         &code_challenge_method=S256&login_hint=Ana%2Btest%40example.test"
    );
    // Read back as a query, every value is the one given.
    let query = url.split_once('?').unwrap().1;
    let pairs = parse_query(query);
    let get = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("login_hint"), Some("Ana+test@example.test"));
    assert_eq!(get("redirect_uri"), Some("http://localhost:49152"));
    assert_eq!(
        get("scope"),
        Some("offline_access https://mail.example.test/IMAP.AccessAsUser.All")
    );
}

#[test]
fn token_request_bodies_carry_no_secret() {
    let body = code_exchange_body(
        "code&x=1",
        "client",
        "http://localhost:1",
        "verifier",
        &["a", "b"],
    );
    assert_eq!(
        body,
        "client_id=client&grant_type=authorization_code&code=code%26x%3D1\
         &redirect_uri=http%3A%2F%2Flocalhost%3A1&code_verifier=verifier&scope=a%20b"
    );
    assert_eq!(
        refresh_body("r/1+", "client", &["a"]),
        "client_id=client&grant_type=refresh_token&refresh_token=r%2F1%2B&scope=a"
    );
    assert!(!body.contains("secret"));
}

#[test]
fn a_token_answer_with_a_new_refresh_token() {
    let t = parse_token_response(
        200,
        br#"{"token_type":"Bearer","scope":"x","expires_in":3599,"ext_expires_in":3599,
             "access_token":"at-1","refresh_token":"rt-2","id_token":"a.b.c"}"#,
    )
    .unwrap();
    assert_eq!(t.access_token, "at-1");
    assert_eq!(t.refresh_token.as_deref(), Some("rt-2"));
    assert_eq!(t.id_token.as_deref(), Some("a.b.c"));
    assert_eq!(t.expires_in, 3599);
    let shown = format!("{t:?}");
    assert!(!shown.contains("at-1") && !shown.contains("rt-2"));
}

#[test]
fn a_token_answer_without_a_refresh_token_or_lifetime() {
    let t = parse_token_response(200, br#"{"token_type":"bearer","access_token":"at"}"#).unwrap();
    assert_eq!(t.refresh_token, None);
    assert_eq!(t.id_token, None);
    assert_eq!(t.expires_in, DEFAULT_LIFETIME_S);
}

#[test]
fn expires_in_may_be_a_string_and_is_capped() {
    let t = parse_token_response(
        200,
        br#"{"token_type":"Bearer","access_token":"at","expires_in":"4000"}"#,
    )
    .unwrap();
    assert_eq!(t.expires_in, 4000);
    let t = parse_token_response(
        200,
        br#"{"token_type":"Bearer","access_token":"at","expires_in":99999999}"#,
    )
    .unwrap();
    assert_eq!(t.expires_in, 30 * 60 * 60);
    let t = parse_token_response(
        200,
        br#"{"token_type":"Bearer","access_token":"at","expires_in":"soon"}"#,
    )
    .unwrap();
    assert_eq!(t.expires_in, DEFAULT_LIFETIME_S);
}

#[test]
fn unusable_token_answers_are_malformed() {
    for (body, reason) in [
        (&b"<html>"[..], "not JSON"),
        (br#"{"token_type":"Bearer"}"#, "no access token"),
        (
            br#"{"token_type":"Bearer","access_token":""}"#,
            "no access token",
        ),
        (
            br#"{"token_type":"mac","access_token":"at"}"#,
            "not a bearer token",
        ),
        (
            br#"{"token_type":"Bearer","access_token":"a\r\nb"}"#,
            "an access token with unusable characters",
        ),
        (
            br#"{"token_type":"Bearer","access_token":"a b"}"#,
            "an access token with unusable characters",
        ),
    ] {
        assert_eq!(
            parse_token_response(200, body),
            Err(TokenError::Malformed(reason)),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
    assert_eq!(
        parse_token_response(500, br#"{"message":"down"}"#),
        Err(TokenError::Malformed(
            "an error answer without an error code"
        ))
    );
}

fn refused(status: u16, body: &str) -> OAuthError {
    match parse_token_response(status, body.as_bytes()) {
        Err(TokenError::Refused(e)) => e,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn error_answers_are_classified() {
    // Written from Microsoft's documentation of the error answer; the
    // descriptions are synthetic.
    let e = refused(
        400,
        r#"{"error":"invalid_grant","error_description":"AADSTS700082: The refresh token has expired due to inactivity. Trace ID: 0000","error_codes":[700082],"timestamp":"2026-12-03 00:00:00Z"}"#,
    );
    assert_eq!(e.error, "invalid_grant");
    assert_eq!(e.codes, vec![700_082]);
    assert_eq!(e.class(), ErrorClass::SignInAgain);
    assert!(!format!("{e:?}").contains("Trace"));

    let e = refused(
        400,
        r#"{"error":"interaction_required","error_description":"AADSTS50076: synthetic","error_codes":[50076]}"#,
    );
    assert_eq!(e.class(), ErrorClass::SignInAgain);
    assert_eq!(
        refused(400, r#"{"error":"consent_required","error_codes":[65001]}"#).class(),
        ErrorClass::SignInAgain
    );
    assert_eq!(
        refused(400, r#"{"error":"access_denied"}"#).class(),
        ErrorClass::Cancelled
    );
    assert_eq!(
        refused(503, r#"{"error":"temporarily_unavailable"}"#).class(),
        ErrorClass::Temporary
    );
    assert_eq!(
        refused(401, r#"{"error":"invalid_client"}"#).class(),
        ErrorClass::Other
    );
    // An error object in a 200 answer is still an error.
    assert_eq!(
        refused(200, r#"{"error":"invalid_request"}"#).error,
        "invalid_request"
    );
}

#[test]
fn the_redirect_needs_the_expected_state() {
    assert_eq!(
        parse_redirect("code=abc&state=s1", "s1"),
        Redirect::Code("abc".into())
    );
    assert_eq!(parse_redirect("code=abc&state=s2", "s1"), Redirect::NotOurs);
    assert_eq!(parse_redirect("code=abc", "s1"), Redirect::NotOurs);
    assert_eq!(parse_redirect("state=s1", "s1"), Redirect::NotOurs);
    assert_eq!(parse_redirect("", "s1"), Redirect::NotOurs);
    // A repeated state or code is not an answer.
    assert_eq!(
        parse_redirect("code=a&state=s1&state=s1", "s1"),
        Redirect::NotOurs
    );
    assert_eq!(
        parse_redirect("code=a&code=b&state=s1", "s1"),
        Redirect::NotOurs
    );
    match parse_redirect(
        "error=access_denied&error_description=AADSTS65004%3A+User+declined.&state=s1",
        "s1",
    ) {
        Redirect::Error(e) => {
            assert_eq!(e.error, "access_denied");
            assert_eq!(
                e.description.as_deref(),
                Some("AADSTS65004: User declined.")
            );
            assert_eq!(e.class(), ErrorClass::Cancelled);
        }
        other => panic!("{other:?}"),
    }
    // An error with another state is not ours either.
    assert_eq!(
        parse_redirect("error=access_denied&state=x", "s1"),
        Redirect::NotOurs
    );
}

#[test]
fn query_values_decode_plus_and_percent() {
    assert_eq!(form_decode_value("a+b%20c%2B"), Some("a b c+".into()));
    assert_eq!(form_decode_value("%zz"), None);
    assert_eq!(form_decode_value("%4"), None);
    assert_eq!(form_decode_value("%FF"), None);
    assert_eq!(form_encode_value("é"), "%C3%A9");
}

fn jwt(payload: &str) -> String {
    format!(
        "{}.{}.sig",
        base64url(br#"{"alg":"RS256"}"#),
        base64url(payload.as_bytes())
    )
}

#[test]
fn id_token_claims_are_read_without_the_signature() {
    let c = id_claims(&jwt(
        r#"{"email":"Ana@Example.test","preferred_username":"ana@example.test","tid":"t1","oid":"o1"}"#,
    ))
    .unwrap();
    assert_eq!(c.email.as_deref(), Some("Ana@Example.test"));
    assert_eq!(c.tid.as_deref(), Some("t1"));
    assert!(c.is_address(" ana@EXAMPLE.test "));
    assert!(!c.is_address("bo@example.test"));
    assert_eq!(c.signed_in_as(), Some("Ana@Example.test"));
    assert!(!format!("{c:?}").contains("example"));

    // Without email, preferred_username is compared.
    let c = id_claims(&jwt(r#"{"preferred_username":"ana@example.test"}"#)).unwrap();
    assert!(c.is_address("ana@example.test"));
    // A name that is not an address is not offered as one.
    let c = id_claims(&jwt(r#"{"preferred_username":"Ana"}"#)).unwrap();
    assert_eq!(c.signed_in_as(), None);
    assert!(!c.is_address("ana@example.test"));

    assert_eq!(id_claims("not-a-jwt"), None);
    assert_eq!(id_claims("a.!!!.c"), None);
    assert_eq!(
        id_claims(&format!("a.{}.c", base64url(b"[1]"))),
        Some(IdClaims::default())
    );
}

#[test]
fn renewal_starts_five_minutes_before_expiry() {
    let received = 1_000_000;
    let until = expires_at(received, 3600);
    assert_eq!(until, received + 3_600_000);
    assert!(!needs_renewal(received, until));
    assert!(!needs_renewal(until - RENEW_MARGIN_MS - 1, until));
    assert!(needs_renewal(until - RENEW_MARGIN_MS, until));
    assert!(needs_renewal(until + 1, until));
    // A token shorter than the margin is renewed at once.
    assert!(needs_renewal(received, expires_at(received, 60)));
}

#[test]
fn constant_time_equality() {
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"ab"));
}
