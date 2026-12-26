//! Módulo de segurança e criptografia do Walabi.
//!
//! Coleções protegidas usam Argon2id para derivação de chave e
//! XChaCha20-Poly1305 (AEAD) para criptografia autenticada.
//! Salt aleatório por coleção, nonce único por operação, zeroize para segredos.

use crate::core::models::SearchError;
use argon2::{Argon2, PasswordHasher, password_hash::SaltString};
use chacha20poly1305::{
    XChaCha20Poly1305, Key, XNonce,
    aead::{Aead, KeyInit},
};
use rand::rngs::OsRng;
use std::path::PathBuf;
use zeroize::Zeroize;

/// Parâmetros de derivação de chave (Argon2id).
pub struct KdfParams {
    pub memory_cost: u32,   // KiB
    pub time_cost: u32,     // iterações
    pub parallelism: u32,   // threads
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            memory_cost: 65536, // 64 MiB
            time_cost: 3,
            parallelism: 4,
        }
    }
}

/// Deriva uma chave de 32 bytes a partir da senha e salt usando Argon2id.
pub fn derive_key(password: &str, salt: &[u8], params: &KdfParams) -> Result<Vec<u8>, SearchError> {
    let argon2 = Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(params.memory_cost, params.time_cost, params.parallelism, Some(32))
            .map_err(|e| SearchError::Other(format!("parâmetros Argon2 inválidos: {}", e)))?,
    );

    let salt_str = SaltString::encode_b64(salt)
        .map_err(|e| SearchError::Other(format!("salt inválido: {}", e)))?;

    let hash = argon2
        .hash_password(password.as_bytes(), &salt_str)
        .map_err(|e| SearchError::Other(format!("falha na derivação de chave: {}", e)))?;

    let hash_bytes = hash.hash.ok_or_else(|| {
        SearchError::Other("hash vazio".to_string())
    })?;

    let mut key = hash_bytes.as_bytes().to_vec();
    if key.len() < 32 {
        return Err(SearchError::Other("chave derivada muito curta".to_string()));
    }
    key.truncate(32);
    Ok(key)
}

/// Criptografa dados com XChaCha20-Poly1305.
/// Retorna (nonce de 24 bytes, ciphertext).
pub fn encrypt(plaintext: &[u8], key: &[u8]) -> Result<(Vec<u8>, Vec<u8>), SearchError> {
    if key.len() != 32 {
        return Err(SearchError::Other("chave deve ter 32 bytes".to_string()));
    }
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    // Nonce aleatório de 24 bytes
    let mut nonce_bytes = [0u8; 24];
    use rand::RngCore;
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|e| SearchError::Other(format!("falha na criptografia: {}", e)))?;

    Ok((nonce_bytes.to_vec(), ciphertext))
}

/// Descriptografa dados com XChaCha20-Poly1305.
pub fn decrypt(ciphertext: &[u8], key: &[u8], nonce: &[u8]) -> Result<Vec<u8>, SearchError> {
    if key.len() != 32 {
        return Err(SearchError::Other("chave deve ter 32 bytes".to_string()));
    }
    if nonce.len() != 24 {
        return Err(SearchError::Other("nonce deve ter 24 bytes".to_string()));
    }
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = XNonce::from_slice(nonce);
    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| SearchError::Other(format!("falha na descriptografia (senha incorreta ou dados corrompidos): {}", e)))?;
    Ok(plaintext)
}

/// Gera um salt aleatório de 16 bytes.
pub fn generate_salt() -> Vec<u8> {
    let mut salt = vec![0u8; 16];
    use rand::RngCore;
    OsRng.fill_bytes(&mut salt);
    salt
}

/// Limpa uma string de senha da memória.
pub fn zeroize_string(s: &mut String) {
    s.zeroize();
}

/// Criptografa uma coleção protegida: deriva chave, gera salt, criptografa payload.
/// Retorna (salt, nonce, ciphertext).
pub fn protect_collection(
    password: &str,
    plaintext: &[u8],
    params: &KdfParams,
) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>), SearchError> {
    let salt = generate_salt();
    let key = derive_key(password, &salt, params)?;
    let (nonce, ciphertext) = encrypt(plaintext, &key)?;
    // Limpar chave
    let mut key = key;
    key.zeroize();
    Ok((salt, nonce, ciphertext))
}

/// Desbloqueia uma coleção protegida.
pub fn unprotect_collection(
    password: &str,
    salt: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
    params: &KdfParams,
) -> Result<Vec<u8>, SearchError> {
    let key = derive_key(password, salt, params)?;
    let plaintext = decrypt(ciphertext, &key, nonce)?;
    let mut key = key;
    key.zeroize();
    Ok(plaintext)
}

/// Caminho para armazenamento de coleções protegidas (arquivo binário).
pub fn protected_collections_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".local/share/walabi/collections")
}
