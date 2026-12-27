//! Browser endpoint for the Server wire protocol. Only ciphertext crosses the
//! WebSocket. No private key, SSH shell, forwarding or exec API is exported.
use js_sys::{Function, Uint8Array};
use russh::{
    ChannelMsg, ChannelWriteHalf, client,
    keys::{
        Certificate, PrivateKey, PublicKey, PublicKeyOrCertificate,
        ssh_key::private::Ed25519Keypair,
    },
};
use std::{cell::RefCell, sync::Arc};
use tokio::{
    io::{self, AsyncReadExt, AsyncWriteExt, DuplexStream, WriteHalf},
    sync::Mutex,
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

struct Verifier(PublicKey);

impl client::Handler for Verifier {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(matches!(key, PublicKeyOrCertificate::PublicKey { key, .. }
            if key.key_data() == self.0.key_data()))
    }
}

fn emit(callback: &Function, bytes: &[u8]) -> bool {
    callback
        .call1(&JsValue::NULL, &Uint8Array::from(bytes))
        .is_ok()
}

#[wasm_bindgen]
pub struct Tunnel {
    key: RefCell<Option<PrivateKey>>,
    stream: RefCell<Option<DuplexStream>>,
    incoming: Mutex<WriteHalf<DuplexStream>>,
}

#[wasm_bindgen]
impl Tunnel {
    #[wasm_bindgen(constructor)]
    pub fn new(send: Function) -> Result<Tunnel, JsError> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|_| JsError::new("randomness"))?;
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
        let (ssh, socket) = io::duplex(128 * 1024);
        let (mut output, input) = io::split(socket);
        spawn_local(async move {
            let mut buffer = vec![0; 64 * 1024];
            while let Ok(n) = output.read(&mut buffer).await {
                if n == 0 || !emit(&send, &buffer[..n]) {
                    break;
                }
            }
            emit(&send, &[]);
        });
        Ok(Tunnel {
            key: RefCell::new(Some(key)),
            stream: RefCell::new(Some(ssh)),
            incoming: Mutex::new(input),
        })
    }

    pub fn public_key(&self) -> Result<String, JsError> {
        self.key
            .borrow()
            .as_ref()
            .ok_or_else(|| JsError::new("used"))?
            .public_key()
            .to_openssh()
            .map_err(|_| JsError::new("key"))
    }

    pub async fn receive(&self, bytes: Vec<u8>) -> Result<(), JsError> {
        let mut input = self.incoming.lock().await;
        if bytes.is_empty() {
            input.shutdown().await?;
        } else {
            input.write_all(&bytes).await?;
        }
        Ok(())
    }

    pub async fn connect(
        &self,
        folder: String,
        certificate: String,
        registered: String,
    ) -> Result<Session, JsError> {
        let key = self.key.take().ok_or_else(|| JsError::new("used"))?;
        let stream = self.stream.take().ok_or_else(|| JsError::new("used"))?;
        let expected = PublicKey::from_openssh(registered.trim())?;
        let cert = Certificate::from_openssh(certificate.trim())?;
        if cert.public_key() != key.public_key().key_data() {
            return Err(JsError::new("certificate"));
        }
        let mut handle = client::connect_stream(
            Arc::new(client::Config::default()),
            stream,
            Verifier(expected),
        )
        .await?;
        if !handle
            .authenticate_openssh_cert(folder, Arc::new(key), cert)
            .await?
            .success()
        {
            return Err(JsError::new("access"));
        }
        Ok(Session(handle))
    }
}

#[wasm_bindgen]
pub struct Session(client::Handle<Verifier>);

#[wasm_bindgen]
impl Session {
    // The browser owns the timer. russh's native Tokio timer isn't available in WASM.
    pub async fn ping(&self) -> Result<(), JsError> {
        self.0.send_ping().await?;
        Ok(())
    }

    pub async fn open(&self, files: bool, output: Function) -> Result<Port, JsError> {
        let subsystem = if files {
            "puppyone-files"
        } else {
            "puppyone-agent-session"
        };
        let mut channel = self.0.channel_open_session().await?;
        channel.request_subsystem(true, subsystem).await?;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure | ChannelMsg::Close) | None => {
                    return Err(JsError::new("not_allowed"));
                }
                _ => {}
            }
        }
        let (mut read, write) = channel.split();
        spawn_local(async move {
            while let Some(message) = read.wait().await {
                match message {
                    ChannelMsg::Data { data } => {
                        if !data.is_empty() && !emit(&output, &data) {
                            break;
                        }
                    }
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
            emit(&output, &[]);
        });
        Ok(Port(write))
    }
}

#[wasm_bindgen]
pub struct Port(ChannelWriteHalf<client::Msg>);

#[wasm_bindgen]
impl Port {
    pub async fn write(&self, data: Vec<u8>) -> Result<(), JsError> {
        self.0.data_bytes(data).await?;
        Ok(())
    }
}
