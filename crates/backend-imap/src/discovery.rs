//! Finding the IMAP and submission servers of an email address from the
//! SRV records of RFC 6186 and RFC 8314 (RFC numbers unverified, see the
//! architecture document). No password is involved. See "Adding the
//! account" under "P5: IMAP account (early, D33)".

use nomailer_core::shell::Dns;
use nomailer_core::shell::dns::SrvRecord;

use crate::{AccountAddress, Endpoint, Security};

/// The best target of a set of SRV records: lowest priority, then highest
/// weight, in a fixed order so that results repeat. `.` means "not offered".
fn best(mut records: Vec<SrvRecord>) -> Option<SrvRecord> {
    records.sort_by(|a, b| a.priority.cmp(&b.priority).then(b.weight.cmp(&a.weight)));
    records
        .into_iter()
        .find(|r| r.target != "." && !r.target.is_empty() && r.port != 0)
}

fn ascii_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

async fn lookup<D: Dns>(
    dns: &D,
    domain: &str,
    services: [(&str, Security); 2],
) -> Option<Endpoint> {
    for (service, security) in services {
        if let Ok(records) = dns.srv(&format!("{service}.{domain}")).await
            && let Some(record) = best(records)
            && ascii_host(&record.target)
        {
            return Some(Endpoint {
                host: record.target.trim_end_matches('.').to_ascii_lowercase(),
                port: record.port,
                security,
            });
        }
    }
    None
}

/// The account address for `email` when its domain publishes both an IMAP
/// and a submission server, implicit TLS preferred; `None` otherwise.
pub async fn discover<D: Dns>(dns: &D, email: &str) -> Option<AccountAddress> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    if local.is_empty() || !ascii_host(domain) {
        return None;
    }
    let domain = domain.to_ascii_lowercase();
    let imap = lookup(
        dns,
        &domain,
        [
            ("_imaps._tcp", Security::Tls),
            ("_imap._tcp", Security::StartTls),
        ],
    )
    .await?;
    let smtp = lookup(
        dns,
        &domain,
        [
            ("_submissions._tcp", Security::Tls),
            ("_submission._tcp", Security::StartTls),
        ],
    )
    .await?;
    Some(AccountAddress {
        imap,
        smtp,
        address: email.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use nomailer_core::shell::dns::DnsError;

    use super::*;

    struct FakeDns(HashMap<&'static str, Vec<SrvRecord>>);

    impl Dns for FakeDns {
        async fn srv(&self, name: &str) -> Result<Vec<SrvRecord>, DnsError> {
            self.0.get(name).cloned().ok_or(DnsError::NotFound)
        }
    }

    fn srv(priority: u16, weight: u16, port: u16, target: &str) -> SrvRecord {
        SrvRecord {
            priority,
            weight,
            port,
            target: target.into(),
        }
    }

    #[tokio::test]
    async fn implicit_tls_is_preferred_and_records_are_ranked() {
        let dns = FakeDns(HashMap::from([
            (
                "_imaps._tcp.example.test",
                vec![
                    srv(10, 0, 993, "backup.example.test"),
                    srv(0, 5, 993, "IMAP.example.test"),
                ],
            ),
            (
                "_imap._tcp.example.test",
                vec![srv(0, 0, 143, "plain.example.test")],
            ),
            ("_submissions._tcp.example.test", vec![srv(0, 0, 0, ".")]),
            (
                "_submission._tcp.example.test",
                vec![srv(0, 0, 587, "smtp.example.test")],
            ),
        ]));
        let found = discover(&dns, "user@Example.test").await.unwrap();
        assert_eq!(found.imap.host, "imap.example.test");
        assert_eq!((found.imap.port, found.imap.security), (993, Security::Tls));
        // "." means not offered: the STARTTLS record is used.
        assert_eq!(found.smtp.host, "smtp.example.test");
        assert_eq!(found.smtp.security, Security::StartTls);
        assert_eq!(found.address, "user@Example.test");
    }

    #[tokio::test]
    async fn both_servers_are_needed() {
        let dns = FakeDns(HashMap::from([(
            "_imaps._tcp.example.test",
            vec![srv(0, 0, 993, "imap.example.test")],
        )]));
        assert_eq!(discover(&dns, "user@example.test").await, None);
        assert_eq!(discover(&dns, "not an address").await, None);
    }
}
