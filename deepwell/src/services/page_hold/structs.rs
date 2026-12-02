use std::net::IpAddr;

use crate::types::Reference;

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePageHoldInput {
    pub page: Reference<'static>,
    pub reason: String,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LiftPageHoldInput {
    pub page: Reference<'static>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageHoldInput {
    pub page: Reference<'static>,
}
