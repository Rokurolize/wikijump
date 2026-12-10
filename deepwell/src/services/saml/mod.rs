mod service;
mod structs;
mod xml;

pub use self::service::SamlService;
pub use self::structs::{
    ConsumeSamlAssertionInput, CreateSamlProviderInput, LinkSamlUserInput,
    SamlAuthnRequestOutput, SamlLoginOutput, SamlProviderView, SamlUserLinkView,
    StartSamlAuthnInput, UpdateSamlProviderInput,
};
pub use self::xml::{
    ParsedSamlResponse, build_authn_request_xml, normalize_pem_certificate,
    parse_saml_response, validate_saml_assertion,
};
