//! The door's test face (feature `testing`, never in a product's normal build): a row reaches a fake vendor through
//! the real [`Client`](crate::Client), TLS, list and all, with a CA made at run time and a simulated network
//! the row controls (M m/96026, for agora's remote rows: ergon:I/agora-egress-declared).
//!
//! - [`pki`]: a CA and a leaf for some names, made in memory by rcgen and never written anywhere; [`roots`] trusts
//!   it, [`acceptor`] serves its leaf.
//! - [`SimDial`]: a dial onto anemnez-sim's network: the fake listens there under the vendor's own name, so the
//!   client sends that name for SNI and checks the certificate against it, and no row holds a loopback port.
//!
//! Take it as a dev-dependency feature only: `anemnez-connector-host = { …, features = ["testing"] }` under
//! `[dev-dependencies]`.

use std::sync::{Arc, Mutex};

use anemnez_sim::net::{SimHost, SimNet};
use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::{self, RootCertStore, ServerConfig};

use crate::{Dial, Dialled, Io};

/// A CA, and a leaf it signed for some names: held in memory only.
pub struct Pki {
    pub root: CertificateDer<'static>,
    pub leaf: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

/// A fresh CA and a leaf it signed for `names`.
///
/// # Panics
/// rcgen can't make a key or a certificate: a broken build, never a row's input.
#[must_use]
#[allow(clippy::expect_used)] // A test face: a CA that can't be made is a broken build, said by name.
pub fn pki(names: &[&str]) -> Pki {
    let ca_key = KeyPair::generate().expect("a CA key");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("CA params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = ca_params.self_signed(&ca_key).expect("a CA");
    let leaf_key = KeyPair::generate().expect("a leaf key");
    let leaf_params =
        CertificateParams::new(names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>()).expect("leaf params");
    let leaf = leaf_params.signed_by(&leaf_key, &ca, &ca_key).expect("a leaf");
    Pki {
        root: ca.der().clone(),
        leaf: leaf.der().clone(),
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    }
}

/// A trust store holding `of`'s CA alone: hand it to `Client::with_dial` or `with_dial_classes`.
///
/// # Panics
/// The CA isn't a certificate rustls takes: a broken build.
#[must_use]
#[allow(clippy::expect_used)]
pub fn roots(of: &Pki) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add(of.root.clone()).expect("the CA as a root");
    store
}

/// A TLS acceptor presenting `pki`'s leaf, for the fake vendor's side.
///
/// # Panics
/// The leaf and key don't make a server config: a broken build.
#[must_use]
#[allow(clippy::expect_used)]
pub fn acceptor(pki: &Pki) -> TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], pki.key.clone_key())
        .expect("a server config");
    TlsAcceptor::from(Arc::new(config))
}

/// A dial onto anemnez-sim's network that records every `host:port` it was asked for.
pub struct SimDial {
    host: SimHost,
    dialled: Mutex<Vec<String>>,
}

impl SimDial {
    /// The connector's dial on `net`, nothing dialled yet.
    #[must_use]
    pub fn on(net: &SimNet) -> SimDial {
        SimDial { host: net.host("connector", "connector"), dialled: Mutex::new(Vec::new()) }
    }

    /// Each `host:port` the client asked for, in order.
    #[must_use]
    pub fn dialled(&self) -> Vec<String> {
        self.dialled.lock().map(|d| d.clone()).unwrap_or_default()
    }
}

impl Dial for SimDial {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> Dialled<'a> {
        Box::pin(async move {
            let addr = format!("{host}:{port}");
            if let Ok(mut d) = self.dialled.lock() {
                d.push(addr.clone());
            }
            Ok(Box::new(self.host.connect(&addr).await?) as Box<dyn Io>)
        })
    }
}
