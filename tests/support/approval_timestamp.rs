// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

use std::{fs, path::Path, process::Command};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const CONFIG: &str = r#"
[req]
distinguished_name = dn
[dn]
[root]
basicConstraints = critical,CA:true
keyUsage = critical,keyCertSign,cRLSign
[tsa_cert]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,timeStamping
[tsa]
default_tsa = issuer
[issuer]
serial = serial
signer_cert = tsa.pem
certs = root.pem
signer_key = tsa.key
signer_digest = sha256
default_policy = 1.3.6.1.4.1.55555.1
digests = sha256
ess_cert_id_chain = no
"#;

fn openssl(directory: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("openssl")
        .current_dir(directory)
        .env("OPENSSL_CONF", directory.join("fixture.cnf"))
        .args(args)
        .output()
        .expect("OpenSSL is required for the timestamp integration fixture");
    assert!(output.status.success(), "{args:?}: {output:?}");
    output.stdout
}

/// Create a fictional TSA with a separate issuing root and a timestamp-only leaf.
pub(super) fn issuer(directory: &Path) -> Value {
    fs::write(directory.join("fixture.cnf"), CONFIG).expect("TSA configuration");
    fs::write(directory.join("serial"), "01\n").expect("TSA serial");
    openssl(
        directory,
        &[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-config",
            "fixture.cnf",
            "-extensions",
            "root",
            "-subj",
            "/CN=Fixture root",
            "-days",
            "2",
            "-keyout",
            "root.key",
            "-out",
            "root.pem",
        ],
    );
    openssl(
        directory,
        &[
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-config",
            "fixture.cnf",
            "-subj",
            "/CN=Fixture timestamp authority",
            "-keyout",
            "tsa.key",
            "-out",
            "tsa.csr",
        ],
    );
    openssl(
        directory,
        &[
            "x509",
            "-req",
            "-in",
            "tsa.csr",
            "-CA",
            "root.pem",
            "-CAkey",
            "root.key",
            "-set_serial",
            "2",
            "-days",
            "1",
            "-extfile",
            "fixture.cnf",
            "-extensions",
            "tsa_cert",
            "-out",
            "tsa.pem",
        ],
    );
    let certificate = |file| json!({"rawBytes": STANDARD.encode(openssl(directory, &["x509", "-in", file, "-outform", "DER"]))});
    json!({
        "mediaType": "application/vnd.dev.sigstore.trustedroot+json;version=0.1",
        "timestampAuthorities": [{
            "certChain": {"certificates": [certificate("tsa.pem"), certificate("root.pem")]}
        }]
    })
}

/// Have the fictional TSA stamp the exact bytes, returning a DER TimeStampResp.
pub(super) fn response(directory: &Path, artifact: &[u8]) -> Vec<u8> {
    fs::write(directory.join("artifact"), artifact).expect("timestamp subject");
    openssl(
        directory,
        &[
            "ts",
            "-query",
            "-config",
            "fixture.cnf",
            "-sha256",
            "-cert",
            "-data",
            "artifact",
            "-out",
            "request.tsq",
        ],
    );
    openssl(
        directory,
        &[
            "ts",
            "-reply",
            "-config",
            "fixture.cnf",
            "-queryfile",
            "request.tsq",
            "-out",
            "response.tsr",
        ],
    );
    fs::read(directory.join("response.tsr")).expect("timestamp response")
}

pub(super) fn bare_token(directory: &Path, proof: &[u8]) -> Vec<u8> {
    fs::write(directory.join("wrapped.tsr"), proof).expect("wrapped response");
    openssl(
        directory,
        &[
            "ts",
            "-reply",
            "-in",
            "wrapped.tsr",
            "-token_out",
            "-out",
            "bare.der",
        ],
    );
    fs::read(directory.join("bare.der")).expect("bare timestamp token")
}
