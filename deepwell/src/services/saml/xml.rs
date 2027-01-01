use crate::error::prelude::{Error, ErrorType, Result};
use crate::models::saml_identity_provider::Model as SamlProviderModel;
use data_encoding::BASE64;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::borrow::Cow;
use std::collections::BTreeMap;
use subtle::ConstantTimeEq;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

pub const SAML_STATUS_SUCCESS: &str = "urn:oasis:names:tc:SAML:2.0:status:Success";
const CLOCK_SKEW_SECONDS: i64 = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSamlResponse {
    pub response_id: Option<String>,
    pub in_response_to: Option<String>,
    pub destination: Option<String>,
    pub response_issuer: Option<String>,
    pub status_code: Option<String>,
    pub assertion_issuer: Option<String>,
    pub name_id: Option<String>,
    pub name_id_format: Option<String>,
    pub not_before: Option<OffsetDateTime>,
    pub not_on_or_after: Option<OffsetDateTime>,
    pub audiences: Vec<String>,
    pub attributes: BTreeMap<String, Vec<String>>,
    pub x509_certificates: Vec<String>,
}

fn escape_xml_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn normalize_pem_certificate(pem: &str) -> String {
    pem.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("")
}

pub fn build_authn_request_xml(
    request_id: &str,
    issue_instant: OffsetDateTime,
    acs_url: &str,
    sp_entity_id: &str,
    destination_sso_url: &str,
    name_id_format: &str,
) -> Result<String> {
    let instant = issue_instant
        .format(&Rfc3339)
        .map_err(|_| Error::new("failed to format SAML IssueInstant", ErrorType::Saml))?;
    Ok(format!(
        concat!(
            r#"<samlp:AuthnRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol" "#,
            r#"xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion" "#,
            r#"ID="{id}" Version="2.0" IssueInstant="{instant}" "#,
            r#"Destination="{dest}" AssertionConsumerServiceURL="{acs}" "#,
            r#"ProtocolBinding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST">"#,
            r#"<saml:Issuer>{issuer}</saml:Issuer>"#,
            r#"<samlp:NameIDPolicy Format="{format}" AllowCreate="true"/>"#,
            r#"</samlp:AuthnRequest>"#,
        ),
        id = escape_xml_attr(request_id),
        instant = escape_xml_attr(&instant),
        dest = escape_xml_attr(destination_sso_url),
        acs = escape_xml_attr(acs_url),
        issuer = escape_xml_attr(sp_entity_id),
        format = escape_xml_attr(name_id_format),
    ))
}

fn local_name(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, local)) => local,
        None => name,
    }
}

fn unescape_xml_attribute(value: &str) -> Result<Cow<'_, str>> {
    let value =
        quick_xml::escape::unescape_with(value, quick_xml::escape::resolve_xml_entity)
            .map_err(|_| {
                Error::new("invalid UTF-8 attribute in SAML response", ErrorType::Saml)
            })?;
    Ok(value)
}

fn validate_xml_attributes(e: &quick_xml::events::BytesStart<'_>) -> Result<()> {
    for attr in e.attributes() {
        let attr = attr.map_err(|_| {
            Error::new("malformed XML attribute in SAML response", ErrorType::Saml)
        })?;
        unescape_xml_attribute(attr.value.as_ref())?;
    }
    Ok(())
}

fn attr_value(
    e: &quick_xml::events::BytesStart<'_>,
    key: &str,
) -> Result<Option<String>> {
    for attr in e.attributes() {
        let attr = attr.map_err(|_| {
            Error::new("malformed XML attribute in SAML response", ErrorType::Saml)
        })?;
        if local_name(attr.key.as_ref()) == key {
            return Ok(Some(
                unescape_xml_attribute(attr.value.as_ref())?.into_owned(),
            ));
        }
    }
    Ok(None)
}

enum TextTarget {
    ResponseIssuer,
    AssertionIssuer,
    NameId,
    Audience,
    AttributeValue(String),
    X509Certificate,
}

/// Adds to the element being collected, because one element's text arrives as several events when references, comments or CDATA sections interrupt it.
fn append_text(current: &mut Option<(TextTarget, String)>, text: &str) {
    if let Some((_, collected)) = current {
        collected.push_str(text);
    }
}

fn record_text(parsed: &mut ParsedSamlResponse, target: TextTarget, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let text = text.to_owned();
    match target {
        TextTarget::ResponseIssuer => parsed.response_issuer = Some(text),
        TextTarget::AssertionIssuer => parsed.assertion_issuer = Some(text),
        TextTarget::NameId => parsed.name_id = Some(text),
        TextTarget::Audience => parsed.audiences.push(text),
        TextTarget::AttributeValue(name) => {
            parsed.attributes.entry(name).or_default().push(text);
        }
        TextTarget::X509Certificate => {
            let certificate = normalize_pem_certificate(&text);
            parsed.x509_certificates.push(certificate);
        }
    }
}

pub fn parse_saml_response(saml_response_b64: &str) -> Result<ParsedSamlResponse> {
    let cleaned: String = saml_response_b64
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let xml_bytes = BASE64.decode(cleaned.as_bytes()).map_err(|_| {
        Error::new("SAMLResponse is not valid base64", ErrorType::BadRequest)
    })?;
    let xml_str = String::from_utf8(xml_bytes).map_err(|_| {
        Error::new("SAMLResponse is not valid UTF-8", ErrorType::BadRequest)
    })?;

    let mut reader = Reader::from_str(&xml_str);

    let mut parsed = ParsedSamlResponse {
        response_id: None,
        in_response_to: None,
        destination: None,
        response_issuer: None,
        status_code: None,
        assertion_issuer: None,
        name_id: None,
        name_id_format: None,
        not_before: None,
        not_on_or_after: None,
        audiences: Vec::new(),
        attributes: BTreeMap::new(),
        x509_certificates: Vec::new(),
    };

    let mut in_assertion = false;
    let mut current_text: Option<(TextTarget, String)> = None;
    let mut current_attr_name: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                validate_xml_attributes(&e)?;
                match local_name(e.name().as_ref()) {
                    "Response" => {
                        parsed.response_id = attr_value(&e, "ID")?;
                        parsed.in_response_to = attr_value(&e, "InResponseTo")?;
                        parsed.destination = attr_value(&e, "Destination")?;
                    }
                    "Assertion" => {
                        in_assertion = true;
                    }
                    "Issuer" => {
                        let target = if in_assertion {
                            TextTarget::AssertionIssuer
                        } else {
                            TextTarget::ResponseIssuer
                        };
                        current_text = Some((target, String::new()));
                    }
                    "StatusCode" => {
                        if parsed.status_code.is_none() {
                            parsed.status_code = attr_value(&e, "Value")?;
                        }
                    }
                    "NameID" => {
                        parsed.name_id_format = attr_value(&e, "Format")?;
                        current_text = Some((TextTarget::NameId, String::new()));
                    }
                    "Conditions" => {
                        if let Some(nb) = attr_value(&e, "NotBefore")? {
                            parsed.not_before = Some(
                                OffsetDateTime::parse(&nb, &Rfc3339).map_err(|_| {
                                    Error::new(
                                        "invalid SAML NotBefore timestamp",
                                        ErrorType::Saml,
                                    )
                                })?,
                            );
                        }
                        if let Some(noa) = attr_value(&e, "NotOnOrAfter")? {
                            parsed.not_on_or_after = Some(
                                OffsetDateTime::parse(&noa, &Rfc3339).map_err(|_| {
                                    Error::new(
                                        "invalid SAML NotOnOrAfter timestamp",
                                        ErrorType::Saml,
                                    )
                                })?,
                            );
                        }
                    }
                    "Audience" => {
                        current_text = Some((TextTarget::Audience, String::new()));
                    }
                    "Attribute" => {
                        current_attr_name = attr_value(&e, "Name")?;
                    }
                    "AttributeValue" => {
                        if let Some(name) = &current_attr_name {
                            let target = TextTarget::AttributeValue(name.clone());
                            current_text = Some((target, String::new()));
                        }
                    }
                    "X509Certificate" => {
                        current_text = Some((TextTarget::X509Certificate, String::new()));
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                validate_xml_attributes(&e)?;
                match local_name(e.name().as_ref()) {
                    "StatusCode" => {
                        if parsed.status_code.is_none() {
                            parsed.status_code = attr_value(&e, "Value")?;
                        }
                    }
                    "Conditions" => {
                        if let Some(nb) = attr_value(&e, "NotBefore")? {
                            parsed.not_before = Some(
                                OffsetDateTime::parse(&nb, &Rfc3339).map_err(|_| {
                                    Error::new(
                                        "invalid SAML NotBefore timestamp",
                                        ErrorType::Saml,
                                    )
                                })?,
                            );
                        }
                        if let Some(noa) = attr_value(&e, "NotOnOrAfter")? {
                            parsed.not_on_or_after = Some(
                                OffsetDateTime::parse(&noa, &Rfc3339).map_err(|_| {
                                    Error::new(
                                        "invalid SAML NotOnOrAfter timestamp",
                                        ErrorType::Saml,
                                    )
                                })?,
                            );
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => append_text(&mut current_text, e.as_ref()),
            Ok(Event::CData(e)) => append_text(&mut current_text, e.as_ref()),
            Ok(Event::GeneralRef(e)) => {
                let reference = format!("&{};", e.into_inner());
                let text = quick_xml::escape::unescape_with(
                    &reference,
                    quick_xml::escape::resolve_xml_entity,
                )
                .map_err(|_| {
                    Error::new("invalid text content in SAML response", ErrorType::Saml)
                })?;
                append_text(&mut current_text, &text);
            }
            Ok(Event::End(e)) => {
                let qname = e.name();
                let name = local_name(qname.as_ref());
                if name == "Assertion" {
                    in_assertion = false;
                } else if name == "Attribute" {
                    current_attr_name = None;
                }
                if let Some((target, text)) = current_text.take() {
                    record_text(&mut parsed, target, &text);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                bail!(Error::new(
                    "malformed XML in SAMLResponse",
                    ErrorType::BadRequest,
                ));
            }
            _ => {}
        }
    }

    Ok(parsed)
}

pub fn validate_saml_assertion(
    parsed: &ParsedSamlResponse,
    provider: &SamlProviderModel,
    sp_entity_id: &str,
    acs_url: &str,
    expected_request_id: Option<&str>,
    current_time: OffsetDateTime,
) -> Result<String> {
    if parsed.status_code.as_deref() != Some(SAML_STATUS_SUCCESS) {
        bail!(Error::new(
            "SAML response did not indicate Success status",
            ErrorType::InvalidAuthentication,
        ));
    }

    let issuer = parsed
        .assertion_issuer
        .as_deref()
        .or(parsed.response_issuer.as_deref());
    if issuer != Some(provider.entity_id.as_str()) {
        bail!(Error::new(
            "SAML assertion issuer does not match configured identity provider",
            ErrorType::InvalidAuthentication,
        ));
    }

    if let Some(dest) = parsed.destination.as_deref()
        && dest != acs_url
    {
        bail!(Error::new(
            "SAML response Destination does not match ACS URL",
            ErrorType::InvalidAuthentication,
        ));
    }

    if let Some(expected_id) = expected_request_id
        && parsed.in_response_to.as_deref() != Some(expected_id)
    {
        bail!(Error::new(
            "SAML response InResponseTo does not match issued AuthnRequest",
            ErrorType::InvalidAuthentication,
        ));
    }

    if !parsed.audiences.is_empty()
        && !parsed.audiences.iter().any(|aud| aud == sp_entity_id)
    {
        bail!(Error::new(
            "SAML assertion AudienceRestriction does not include this service provider",
            ErrorType::InvalidAuthentication,
        ));
    }

    let skew = Duration::seconds(CLOCK_SKEW_SECONDS);
    if let Some(not_before) = parsed.not_before
        && current_time + skew < not_before
    {
        bail!(Error::new(
            "SAML assertion is not yet valid",
            ErrorType::InvalidAuthentication,
        ));
    }
    if let Some(not_on_or_after) = parsed.not_on_or_after
        && current_time - skew >= not_on_or_after
    {
        bail!(Error::new(
            "SAML assertion has expired",
            ErrorType::InvalidAuthentication,
        ));
    }

    let expected_cert = normalize_pem_certificate(&provider.x509_certificate_pem);
    if expected_cert.is_empty() {
        bail!(Error::new(
            "SAML identity provider has no valid X.509 certificate configured",
            ErrorType::Saml,
        ));
    }
    if !parsed.x509_certificates.is_empty() {
        let matched = parsed
            .x509_certificates
            .iter()
            .any(|cert| bool::from(cert.as_bytes().ct_eq(expected_cert.as_bytes())));
        if !matched {
            bail!(Error::new(
                "SAML assertion X.509 certificate does not match trusted IdP certificate",
                ErrorType::InvalidAuthentication,
            ));
        }
    }

    let Some(name_id) = parsed
        .name_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        bail!(Error::new(
            "SAML assertion is missing NameID",
            ErrorType::InvalidAuthentication,
        ));
    };

    Ok(name_id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn sample_provider() -> SamlProviderModel {
        SamlProviderModel {
            provider_id: 7,
            slug: str!("okta-corp"),
            display_name: str!("Okta Corp"),
            entity_id: str!("https://idp.example.org/metadata"),
            sso_url: str!("https://idp.example.org/sso"),
            slo_url: None,
            x509_certificate_pem: str!(
                "-----BEGIN CERTIFICATE-----\nMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A\n-----END CERTIFICATE-----"
            ),
            name_id_format: str!(
                "urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress"
            ),
            attribute_email: str!("email"),
            attribute_username: str!("username"),
            enabled: true,
            allow_auto_link_by_email: true,
            created_at: datetime!(2026-01-01 00:00:00 UTC),
            updated_at: None,
        }
    }

    fn sample_response_b64(not_on_or_after: &str, cert: &str) -> String {
        let xml = format!(
            r#"<samlp:Response xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol" xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion" xmlns:ds="http://www.w3.org/2000/09/xmldsig#" ID="_resp1" InResponseTo="_req123" Destination="https://wikijump.example.org/-/sso/saml/acs">
  <saml:Issuer>https://idp.example.org/metadata</saml:Issuer>
  <samlp:Status>
    <samlp:StatusCode Value="urn:oasis:names:tc:SAML:2.0:status:Success"/>
  </samlp:Status>
  <saml:Assertion ID="_assert1" Version="2.0">
    <saml:Issuer>https://idp.example.org/metadata</saml:Issuer>
    <ds:Signature>
      <ds:KeyInfo><ds:X509Data><ds:X509Certificate>{cert}</ds:X509Certificate></ds:X509Data></ds:KeyInfo>
    </ds:Signature>
    <saml:Subject>
      <saml:NameID Format="urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress">alice@example.org</saml:NameID>
    </saml:Subject>
    <saml:Conditions NotBefore="2026-12-10T10:00:00Z" NotOnOrAfter="{not_on_or_after}">
      <saml:AudienceRestriction>
        <saml:Audience>https://wikijump.example.org/saml/sp</saml:Audience>
      </saml:AudienceRestriction>
    </saml:Conditions>
    <saml:AttributeStatement>
      <saml:Attribute Name="email"><saml:AttributeValue>alice@example.org</saml:AttributeValue></saml:Attribute>
      <saml:Attribute Name="username"><saml:AttributeValue>alice</saml:AttributeValue></saml:Attribute>
    </saml:AttributeStatement>
  </saml:Assertion>
</samlp:Response>"#
        );
        BASE64.encode(xml.as_bytes())
    }

    #[test]
    fn builds_valid_authn_request_xml() {
        let xml = build_authn_request_xml(
            "_req_42",
            datetime!(2026-12-10 10:05:00 UTC),
            "https://wikijump.example.org/-/sso/saml/acs",
            "https://wikijump.example.org/saml/sp",
            "https://idp.example.org/sso",
            "urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress",
        )
        .unwrap();
        assert!(xml.contains(r#"ID="_req_42""#));
        assert!(xml.contains(r#"Destination="https://idp.example.org/sso""#));
        assert!(
            xml.contains(
                "<saml:Issuer>https://wikijump.example.org/saml/sp</saml:Issuer>"
            )
        );
    }

    #[test]
    fn parses_and_validates_saml_response() {
        let provider = sample_provider();
        let b64 = sample_response_b64(
            "2026-12-10T10:15:00Z",
            "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A",
        );
        let parsed = parse_saml_response(&b64).unwrap();
        assert_eq!(parsed.in_response_to.as_deref(), Some("_req123"));
        assert_eq!(
            parsed.attributes.get("email"),
            Some(&vec![str!("alice@example.org")])
        );

        let name_id = validate_saml_assertion(
            &parsed,
            &provider,
            "https://wikijump.example.org/saml/sp",
            "https://wikijump.example.org/-/sso/saml/acs",
            Some("_req123"),
            datetime!(2026-12-10 10:05:00 UTC),
        )
        .unwrap();
        assert_eq!(name_id, "alice@example.org");
    }

    #[test]
    fn rejects_expired_assertion_or_mismatched_certificate() {
        let provider = sample_provider();
        let expired_b64 = sample_response_b64(
            "2026-12-10T10:01:00Z",
            "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A",
        );
        let parsed_expired = parse_saml_response(&expired_b64).unwrap();
        assert!(
            validate_saml_assertion(
                &parsed_expired,
                &provider,
                "https://wikijump.example.org/saml/sp",
                "https://wikijump.example.org/-/sso/saml/acs",
                Some("_req123"),
                datetime!(2026-12-10 10:10:00 UTC),
            )
            .is_err()
        );

        let bad_cert_b64 =
            sample_response_b64("2026-12-10T10:15:00Z", "WRONG_CERT_BYTES");
        let parsed_bad_cert = parse_saml_response(&bad_cert_b64).unwrap();
        assert!(
            validate_saml_assertion(
                &parsed_bad_cert,
                &provider,
                "https://wikijump.example.org/saml/sp",
                "https://wikijump.example.org/-/sso/saml/acs",
                Some("_req123"),
                datetime!(2026-12-10 10:05:00 UTC),
            )
            .is_err()
        );
    }

    const SP_ENTITY_ID: &str = "https://wikijump.example.org/saml/sp";
    const ACS_URL: &str = "https://wikijump.example.org/-/sso/saml/acs";
    const CERTIFICATE: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A";

    fn valid_response() -> ParsedSamlResponse {
        let response = sample_response_b64("2026-12-10T10:15:00Z", CERTIFICATE);
        parse_saml_response(&response).unwrap()
    }

    fn validate_at(
        parsed: &ParsedSamlResponse,
        current_time: OffsetDateTime,
    ) -> Result<String> {
        validate_saml_assertion(
            parsed,
            &sample_provider(),
            SP_ENTITY_ID,
            ACS_URL,
            Some("_req123"),
            current_time,
        )
    }

    fn parse_xml(xml: &str) -> Result<ParsedSamlResponse> {
        parse_saml_response(&BASE64.encode(xml.as_bytes()))
    }

    #[test]
    fn tampered_responses_are_refused() {
        type Tamper = fn(&mut ParsedSamlResponse);
        let cases: [(Tamper, &str); 14] = [
            (|r| r.status_code = None, "Success status"),
            (
                |r| {
                    r.status_code =
                        Some(str!("urn:oasis:names:tc:SAML:2.0:status:Responder"))
                },
                "Success status",
            ),
            (
                |r| r.assertion_issuer = Some(str!("https://evil.example")),
                "issuer",
            ),
            (
                |r| {
                    r.assertion_issuer = None;
                    r.response_issuer = None;
                },
                "issuer",
            ),
            (
                |r| r.destination = Some(str!("https://evil.example/acs")),
                "Destination",
            ),
            (|r| r.in_response_to = None, "InResponseTo"),
            (|r| r.in_response_to = Some(str!("_req124")), "InResponseTo"),
            (
                |r| r.audiences = vec![str!("https://other.example/sp")],
                "AudienceRestriction",
            ),
            (
                |r| r.not_before = Some(datetime!(2026-12-10 10:07:01 UTC)),
                "not yet valid",
            ),
            (
                |r| r.not_on_or_after = Some(datetime!(2026-12-10 10:03:00 UTC)),
                "expired",
            ),
            (
                |r| r.x509_certificates = vec![str!("OTHER")],
                "certificate does not match",
            ),
            (|r| r.name_id = None, "missing NameID"),
            (|r| r.name_id = Some(str!(" \n ")), "missing NameID"),
            (
                |r| {
                    r.x509_certificates.clear();
                    r.name_id = None;
                },
                "missing NameID",
            ),
        ];
        for (tamper, reason) in cases {
            let mut response = valid_response();
            tamper(&mut response);
            let error =
                validate_at(&response, datetime!(2026-12-10 10:05:00 UTC)).unwrap_err();
            assert_eq!(
                error.error_type,
                ErrorType::InvalidAuthentication,
                "{reason}"
            );
            assert!(error.message.contains(reason), "{}", error.message);
        }
    }

    #[test]
    fn assertion_window_allows_exactly_two_minutes_of_clock_skew() {
        let response = valid_response();
        for (current_time, refusal) in [
            (
                datetime!(2026-12-10 09:57:59 UTC),
                Some("SAML assertion is not yet valid"),
            ),
            (datetime!(2026-12-10 09:58:00 UTC), None),
            (datetime!(2026-12-10 10:16:59 UTC), None),
            (
                datetime!(2026-12-10 10:17:00 UTC),
                Some("SAML assertion has expired"),
            ),
        ] {
            let error = validate_at(&response, current_time).err();
            let message = error.as_ref().map(|error| error.message.as_str());
            assert_eq!(message, refusal, "{current_time}");
        }
    }

    #[test]
    fn provider_without_a_certificate_trusts_no_assertion() {
        let provider = SamlProviderModel {
            x509_certificate_pem: str!(
                "-----BEGIN CERTIFICATE-----\n\n-----END CERTIFICATE-----"
            ),
            ..sample_provider()
        };
        let error = validate_saml_assertion(
            &valid_response(),
            &provider,
            SP_ENTITY_ID,
            ACS_URL,
            None,
            datetime!(2026-12-10 10:05:00 UTC),
        )
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::Saml);
        assert!(error.message.contains("no valid X.509 certificate"));
    }

    #[test]
    fn response_issuer_is_used_when_the_assertion_names_none() {
        let mut response = valid_response();
        response.assertion_issuer = None;
        let name_id = validate_at(&response, datetime!(2026-12-10 10:05:00 UTC)).unwrap();
        assert_eq!(name_id, "alice@example.org");
    }

    #[test]
    fn unreadable_responses_are_refused() {
        for (response, expected, reason) in [
            (str!("%%%"), ErrorType::BadRequest, "not valid base64"),
            (
                BASE64.encode(&[0xff, 0xfe]),
                ErrorType::BadRequest,
                "not valid UTF-8",
            ),
            (
                BASE64.encode(b"<Response></Assertion>"),
                ErrorType::BadRequest,
                "malformed XML",
            ),
            (
                BASE64.encode(br#"<Response ID="a" ID="b"></Response>"#),
                ErrorType::Saml,
                "malformed XML attribute",
            ),
            (
                BASE64.encode(br#"<Response ID="&unknown;"></Response>"#),
                ErrorType::Saml,
                "invalid UTF-8 attribute",
            ),
            (
                BASE64.encode(b"<NameID>alice&unknown;</NameID>"),
                ErrorType::Saml,
                "invalid text content",
            ),
        ] {
            let error = parse_saml_response(&response).unwrap_err();
            assert_eq!(error.error_type, expected, "{reason}");
            assert!(error.message.contains(reason), "{}", error.message);
        }
    }

    #[test]
    fn html_named_references_are_refused_in_saml() {
        for reference in ["&nbsp;", "&NewLine;"] {
            let attribute = format!(r#"<Response ID="a{reference}b"></Response>"#);
            let text = format!("<NameID>a{reference}b</NameID>");
            for (source, message) in [
                (attribute, "invalid UTF-8 attribute"),
                (text, "invalid text content"),
            ] {
                let error =
                    parse_saml_response(&BASE64.encode(source.as_bytes())).unwrap_err();
                assert_eq!(error.error_type, ErrorType::Saml);
                assert!(
                    error.message.contains(message),
                    "{reference}: {}",
                    error.message
                );
            }
        }
    }

    #[test]
    fn html_named_references_are_refused_in_unused_xml_attributes() {
        for xml in [
            r#"<Response ID="ok" Extra="&nbsp;"></Response>"#,
            r#"<Response ID="ok" Extra="&NewLine;"></Response>"#,
            r#"<StatusCode Value="ok" Extra="&nbsp;"/>"#,
            r#"<Unknown Extra="&nbsp;"/>"#,
        ] {
            let error = parse_xml(xml).unwrap_err();
            assert_eq!(error.error_type, ErrorType::Saml, "{xml}");
            assert!(error.message.contains("invalid UTF-8 attribute"), "{xml}");
        }
        let parsed = parse_xml(
            r#"<Response ID="a&amp;b" Extra="&lt;"><Unknown Extra="&#65;"/></Response>"#,
        )
        .unwrap();
        assert_eq!(parsed.response_id.as_deref(), Some("a&b"));
    }

    #[test]
    fn conditions_are_read_from_open_and_empty_elements() {
        for end in ["/>", "></Conditions>"] {
            let bounds = concat!(
                r#"NotBefore="2026-12-10T10:00:00Z" "#,
                r#"NotOnOrAfter="2026-12-10T10:15:00Z""#,
            );
            let parsed = parse_xml(&format!("<Conditions {bounds}{end}")).unwrap();
            assert_eq!(parsed.not_before, Some(datetime!(2026-12-10 10:00:00 UTC)));
            assert_eq!(
                parsed.not_on_or_after,
                Some(datetime!(2026-12-10 10:15:00 UTC))
            );

            let unbounded = parse_xml(&format!("<Conditions{end}")).unwrap();
            assert_eq!(unbounded.not_before, None);
            assert_eq!(unbounded.not_on_or_after, None);

            for bound in ["NotBefore", "NotOnOrAfter"] {
                let xml = format!(r#"<Conditions {bound}="yesterday"{end}"#);
                let error = parse_xml(&xml).unwrap_err();
                assert_eq!(error.error_type, ErrorType::Saml);
                assert_eq!(error.message, format!("invalid SAML {bound} timestamp"));
            }
        }
    }

    #[test]
    fn nested_status_codes_do_not_replace_the_top_level_status() {
        for nested in [
            r#"<StatusCode Value="nested"/>"#,
            r#"<StatusCode Value="nested"></StatusCode>"#,
        ] {
            let xml = format!(r#"<StatusCode Value="top">{nested}</StatusCode>"#);
            let parsed = parse_xml(&xml).unwrap();
            assert_eq!(parsed.status_code.as_deref(), Some("top"));
        }
    }

    #[test]
    fn irrelevant_markup_and_unnamed_attributes_are_ignored() {
        let parsed = parse_xml(concat!(
            r#"<?xml version="1.0"?><!-- note --><Response>text &amp; more<Extensions/>"#,
            "<Issuer> </Issuer><Attribute><AttributeValue>orphan</AttributeValue>",
            "</Attribute></Response>",
        ))
        .unwrap();
        assert_eq!(parsed.response_id, None);
        assert_eq!(parsed.response_issuer, None);
        assert!(parsed.attributes.is_empty());
    }

    #[test]
    fn interrupted_text_is_read_whole() {
        let parsed = parse_xml(concat!(
            "<Response><Issuer>https://idp.example/?a=1&amp;b=2</Issuer><Assertion>",
            "<NameID>\n mallory&#43;<!-- x -->alice<![CDATA[@example.org]]> </NameID>",
            r#"<Attribute Name="team"><AttributeValue>R &amp; D</AttributeValue>"#,
            "</Attribute></Assertion></Response>",
        ))
        .unwrap();
        assert_eq!(
            parsed.response_issuer.as_deref(),
            Some("https://idp.example/?a=1&b=2")
        );
        assert_eq!(parsed.name_id.as_deref(), Some("mallory+alice@example.org"));
        assert_eq!(parsed.attributes["team"], ["R & D"]);
    }

    #[test]
    fn authn_request_escapes_markup_and_rejects_unrepresentable_times() {
        let build = |issue_instant| {
            build_authn_request_xml(
                r#"a"b"#,
                issue_instant,
                "https://acs.example/?a=1&b='2'",
                "<sp>",
                "https://idp.example",
                "format",
            )
        };
        let xml = build(datetime!(2026-12-10 10:05:00 UTC)).unwrap();
        assert!(xml.contains(r#"ID="a&quot;b""#));
        assert!(xml.contains("https://acs.example/?a=1&amp;b=&apos;2&apos;"));
        assert!(xml.contains("<saml:Issuer>&lt;sp&gt;</saml:Issuer>"));

        let error = build(datetime!(2026-12-10 10:05:00 +00:00:01)).unwrap_err();
        assert_eq!(error.error_type, ErrorType::Saml);
    }
}
