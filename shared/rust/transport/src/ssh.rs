use russh::keys::{PrivateKey, ssh_key::private::Ed25519Keypair};

/// A fresh Ed25519 key.
pub fn new_key() -> PrivateKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("system randomness");
    PrivateKey::from(Ed25519Keypair::from_seed(&seed))
}
/// The key's public half as an OpenSSH line (`ssh-ed25519 AAAA…`).
pub fn public_line(key: &PrivateKey) -> String {
    key.public_key().to_openssh().unwrap_or_default()
}
