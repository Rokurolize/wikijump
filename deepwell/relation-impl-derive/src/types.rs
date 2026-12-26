use crate::util::{make_error, make_ident, private, public};
use proc_macro2::{Punct, Spacing, TokenStream};
use quote::{ToTokens, TokenStreamExt};
use syn::parse::ParseStream;
use syn::{Ident, Visibility};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RelationObjectType {
    Site,
    User,
    Page,
    File,
}

impl RelationObjectType {
    pub fn parse(input: ParseStream) -> syn::Result<Self> {
        let token = input.parse::<Ident>()?.to_string();
        match token.as_str() {
            "Site" => Ok(RelationObjectType::Site),
            "User" => Ok(RelationObjectType::User),
            "Page" => Ok(RelationObjectType::Page),
            "File" => Ok(RelationObjectType::File),
            _ => Err(make_error(format!(
                "invalid relation value '{token}', should match RelationObject",
            ))),
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            RelationObjectType::Site => "Site",
            RelationObjectType::User => "User",
            RelationObjectType::Page => "Page",
            RelationObjectType::File => "File",
        }
    }
}

impl ToTokens for RelationObjectType {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.append(make_ident("RelationObject"));

        tokens.append(Punct::new(':', Spacing::Joint));
        tokens.append(Punct::new(':', Spacing::Alone));

        tokens.append(make_ident(self.value()));
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum GenerateMethod {
    Public,

    PrivateWithStruct,

    PrivateWithoutStruct,

    Skip,
}

impl GenerateMethod {
    pub fn parse(input: ParseStream) -> syn::Result<Self> {
        let value = input.parse::<Ident>()?.to_string();
        match value.as_str() {
            "public" => Ok(GenerateMethod::Public),
            "private" => Ok(GenerateMethod::PrivateWithStruct),
            "private_only" => Ok(GenerateMethod::PrivateWithoutStruct),
            "skip" => Ok(GenerateMethod::Skip),
            _ => Err(make_error(format!("invalid generation setting: {value}"))),
        }
    }

    pub fn settings(self) -> Option<GenerateMethodSettings> {
        match self {
            GenerateMethod::Public => Some(GenerateMethodSettings {
                fn_public: true,
                fn_visibility: public(),
                fn_suffix: "",
                generate_pub_struct: true,
            }),
            GenerateMethod::PrivateWithStruct => Some(GenerateMethodSettings {
                fn_public: false,
                fn_visibility: private(),
                fn_suffix: "_inner",
                generate_pub_struct: true,
            }),
            GenerateMethod::PrivateWithoutStruct => Some(GenerateMethodSettings {
                fn_public: false,
                fn_visibility: private(),
                fn_suffix: "_inner",
                generate_pub_struct: false,
            }),
            GenerateMethod::Skip => None,
        }
    }
}

impl Default for GenerateMethod {
    #[inline]
    fn default() -> Self {
        GenerateMethod::Public
    }
}

pub struct GenerateMethodSettings {
    pub fn_public: bool,
    pub fn_visibility: Visibility,
    pub fn_suffix: &'static str,
    pub generate_pub_struct: bool,
}
