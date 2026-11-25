//! The shell's `Dns` on the `hickory-resolver` stub resolver, using the
//! system's DNS configuration.

use hickory_resolver::TokioResolver;
use nomailer_core::shell::Dns;
use nomailer_core::shell::dns::{DnsError, MxRecord, SrvRecord};

pub struct SystemDns {
    resolver: Result<TokioResolver, String>,
}

impl SystemDns {
    #[must_use]
    pub fn new() -> Self {
        let resolver = TokioResolver::builder_tokio()
            .and_then(hickory_resolver::ResolverBuilder::build)
            .map_err(|e| e.to_string());
        Self { resolver }
    }
}

impl Default for SystemDns {
    fn default() -> Self {
        Self::new()
    }
}

impl Dns for SystemDns {
    async fn srv(&self, name: &str) -> Result<Vec<SrvRecord>, DnsError> {
        let resolver = self
            .resolver
            .as_ref()
            .map_err(|e| DnsError::Failed(e.clone()))?;
        match resolver.srv_lookup(format!("{name}.")).await {
            Ok(lookup) => Ok(lookup
                .answers()
                .iter()
                .filter_map(|record| match &record.data {
                    hickory_resolver::proto::rr::RData::SRV(srv) => Some(SrvRecord {
                        priority: srv.priority,
                        weight: srv.weight,
                        port: srv.port,
                        target: srv.target.to_utf8().trim_end_matches('.').to_owned(),
                    }),
                    _ => None,
                })
                .collect()),
            Err(e) if e.is_no_records_found() => Err(DnsError::NotFound),
            Err(e) => Err(DnsError::Failed(e.to_string())),
        }
    }

    async fn mx(&self, name: &str) -> Result<Vec<MxRecord>, DnsError> {
        let resolver = self
            .resolver
            .as_ref()
            .map_err(|e| DnsError::Failed(e.clone()))?;
        match resolver.mx_lookup(format!("{name}.")).await {
            Ok(lookup) => Ok(lookup
                .answers()
                .iter()
                .filter_map(|record| match &record.data {
                    hickory_resolver::proto::rr::RData::MX(mx) => Some(MxRecord {
                        preference: mx.preference,
                        exchange: mx.exchange.to_utf8().trim_end_matches('.').to_owned(),
                    }),
                    _ => None,
                })
                .collect()),
            Err(e) if e.is_no_records_found() => Err(DnsError::NotFound),
            Err(e) => Err(DnsError::Failed(e.to_string())),
        }
    }
}
