//! `ciber-agente` — verificación TLS de opción A: fijar la huella SHA-256
//! del certificado del servidor.
//!
//! Reglas:
//! - El operador fija en `agente.json` la huella SHA-256 (hex) del certificado
//!   que imprime `ciber-servidor` al arrancar.
//! - El verificador acepta SOLO ese certificado (comparación de la huella
//!   exacta). No usa CA del sistema ni el nombre del host, porque el
//!   certificado es autofirmado y la identidad es la huella.
//! - Las firmas TLS siguen verificándose con el verificador webpki estándar
//!   (para que el servidor demuestre poseer la clave privada).

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, SignatureScheme};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct VerificadorHuella {
    huella_hex: String,
    proveedor: CryptoProvider,
}

impl VerificadorHuella {
    pub fn nuevo(huella_hex: &str) -> Result<Self, String> {
        let h = huella_hex
            .trim()
            .to_ascii_lowercase()
            .replace([':', ' '], "");
        if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("huella_cert debe ser SHA-256 en hex (64 caracteres)".into());
        }
        #[allow(deprecated)] // proveedor estándar; el aviso de PQ es informativo
        let proveedor = rustls::crypto::ring::default_provider();
        Ok(Self {
            huella_hex: h,
            proveedor,
        })
    }
}

fn huella_certificado(cert: &CertificateDer<'_>) -> String {
    let mut h = Sha256::new();
    h.update(cert.as_ref());
    format!("{:x}", h.finalize())
}

impl ServerCertVerifier for VerificadorHuella {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let got = huella_certificado(end_entity);
        if got == self.huella_hex {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::General(format!(
                "huella del certificado del servidor no coincide (esperada {}, recibida {})",
                self.huella_hex, got
            )))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.proveedor.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.proveedor.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.proveedor
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hube_hex_validada() {
        let h = "a".repeat(64);
        assert!(VerificadorHuella::nuevo(&h).is_ok());
        assert!(VerificadorHuella::nuevo("corta").is_err());
        assert!(VerificadorHuella::nuevo(&"z".repeat(64)).is_err());
        // Acepta formato con dos puntos/espacios y mayúsculas.
        let con: String = (0..32)
            .map(|_| "AB:")
            .collect::<String>()
            .trim_end_matches(':')
            .to_string();
        let mut v = con.clone();
        v.push_str(&":".repeat(0));
        assert!(VerificadorHuella::nuevo(&con).is_ok());
    }

    #[test]
    fn huella_certificado_es_sha256() {
        let der = CertificateDer::from(vec![1u8, 2, 3, 4]);
        let got = huella_certificado(&der);
        assert_eq!(got.len(), 64);
        assert_ne!(
            got,
            huella_certificado(&CertificateDer::from(vec![1u8, 2, 3, 5]))
        );
    }
}
