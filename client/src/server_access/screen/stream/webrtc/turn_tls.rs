//! webrtc-ice 0.17 can allocate only over UDP. Keep its TURN client, authentication,
//! permissions and ICE checks, adapting just its datagram framing to TURN over TLS.
//! Each adapter belongs to one peer and one Cloud-issued destination.
use super::{IceServerSpec, RTCIceServer};
use crate::platform::{diagnostics::note, proxy};
use core::net::{IpAddr, Ipv4Addr};
use hyper_util::{client::legacy::connect::proxy::Tunnel, rt::TokioIo};
use std::{
    io,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    task::JoinSet,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{self, pki_types::ServerName},
};
use tower_service::Service;
use url::Url;
use webrtc::{
    ice::url::{ProtoType, SchemeType, Url as IceUrl},
    peer_connection::{RTCPeerConnection, peer_connection_state::RTCPeerConnectionState},
};

const MAX_PACKET: usize = 65507;

pub(super) struct Relay {
    socket: UdpSocket,
    target: Url,
}

fn endpoint(raw: &str) -> Option<Url> {
    let url = IceUrl::parse_url(raw).ok()?;
    if url.scheme != SchemeType::Turns
        || url.proto != ProtoType::Tcp
        || url.port == 0
        || raw.contains(['@', '/', '#'])
    {
        return None;
    }
    // HTTPS here is only for OS proxy selection (including PAC) and CONNECT.
    // Keep DNS resolution with the proxy and verify the original TLS server name.
    let mut target = Url::parse("https://localhost").ok()?;
    if let Ok(ip) = url.host.parse::<IpAddr>() {
        target.set_ip_host(ip).ok()?;
    } else {
        target.set_host(Some(&url.host)).ok()?;
    }
    target.set_port(Some(url.port)).ok()?;
    (!proxy::is_loopback(&target)).then_some(target)
}

fn select(servers: &[IceServerSpec]) -> Option<(Url, &IceServerSpec)> {
    servers
        .iter()
        .filter(|s| {
            s.username.as_ref().is_some_and(|v| !v.is_empty())
                && s.credential.as_ref().is_some_and(|v| !v.is_empty())
        })
        .flat_map(|s| {
            s.urls
                .iter()
                .filter_map(|s| endpoint(s))
                .map(move |url| (url, s))
        })
        .min_by_key(|(url, _)| url.port_or_known_default() != Some(443))
}

impl Relay {
    pub(super) async fn prepare(servers: &[IceServerSpec]) -> Option<(Self, RTCIceServer)> {
        let (target, spec) = select(servers)?;
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.ok()?;
        let addr = socket.local_addr().ok()?;
        let server = RTCIceServer {
            urls: vec![format!("turn:{addr}?transport=udp")],
            username: spec.username.clone()?,
            credential: spec.credential.clone()?,
        };
        Some((Self { socket, target }, server))
    }

    pub(super) fn start(self, pc: Weak<RTCPeerConnection>, tasks: &mut JoinSet<()>) {
        tasks.spawn(async move {
            // Let ordinary LAN / UDP connectivity win without opening a TLS tunnel.
            tokio::time::sleep(Duration::from_millis(200)).await;
            if pc.upgrade().is_none_or(|p| {
                !matches!(
                    p.connection_state(),
                    RTCPeerConnectionState::New | RTCPeerConnectionState::Connecting
                )
            }) {
                return;
            }
            let mut packet = vec![0; MAX_PACKET];
            let init = async {
                // ICE sends separate STUN Binding probes to every URL. Only pin
                // the loopback source of the TURN client's Allocate request.
                loop {
                    let (len, addr) = self
                        .socket
                        .recv_from(&mut packet)
                        .await
                        .map_err(|_| "receive")?;
                    if addr.ip().is_loopback() && is_allocate(&packet[..len]) {
                        self.socket.connect(addr).await.map_err(|_| "bind")?;
                        let mut stream = connect(self.target).await?;
                        stream
                            .write_all(&packet[..len])
                            .await
                            .map_err(|_| "allocate")?;
                        return Ok(stream);
                    }
                }
            };
            match tokio::time::timeout(Duration::from_secs(8), init)
                .await
                .unwrap_or(Err("timeout"))
            {
                Ok(stream) => {
                    note("[cloud-screen][webrtc] TURN TLS connected", &[]);
                    if let Err(err) = forward(self.socket, stream).await {
                        note(
                            "[cloud-screen][webrtc] TURN TLS closed",
                            &[("kind", &format!("{:?}", err.kind()))],
                        );
                    }
                }
                Err(stage) => note(
                    "[cloud-screen][webrtc] TURN TLS unavailable",
                    &[("stage", stage)],
                ),
            }
        });
    }
}

async fn connect(target: Url) -> Result<impl AsyncRead + AsyncWrite + Unpin, &'static str> {
    let host = target
        .host_str()
        .ok_or("host")?
        .trim_matches(['[', ']'])
        .to_owned();
    let name = ServerName::try_from(host.clone()).map_err(|_| "host")?;
    let port = target.port_or_known_default().ok_or("port")?;
    let lookup = target.clone();
    let route = tokio::task::spawn_blocking(move || proxy::proxy_for(&lookup))
        .await
        .map_err(|_| "route")?;
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| "tls_config")?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let stream = if let Some(route) = route {
        let proxy = Url::parse(&route).map_err(|_| "proxy")?;
        if !matches!(proxy.scheme(), "http" | "https")
            || !proxy.username().is_empty()
            || proxy.password().is_some()
        {
            return Err("proxy");
        }
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(config.clone())
            .https_or_http()
            .enable_http1()
            .build();
        let mut tunnel = Tunnel::new(proxy.as_str().parse().map_err(|_| "proxy")?, connector);
        tunnel
            .call(target.as_str().parse().map_err(|_| "target")?)
            .await
            .map_err(|_| "connect")?
    } else {
        let tcp = TcpStream::connect((host.as_str(), port))
            .await
            .map_err(|_| "tcp")?;
        let _ = tcp.set_nodelay(true);
        TokioIo::new(tcp).into()
    };
    TlsConnector::from(Arc::new(config))
        .connect(name, TokioIo::new(stream))
        .await
        .map_err(|_| "tls")
}

async fn forward(socket: UdpSocket, stream: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    // Do not cancel a partial stream read when a new local datagram arrives.
    let inbound = async {
        let mut buf = vec![0; MAX_PACKET];
        loop {
            let packet = read_frame(&mut reader, &mut buf).await?;
            socket.send(packet).await?;
        }
    };
    let outbound = async {
        let mut buf = vec![0; MAX_PACKET];
        loop {
            let len = socket.recv(&mut buf).await?;
            if frame_len(&buf[..len]).ok() == Some(len) {
                writer.write_all(&buf[..len]).await?;
                writer.flush().await?;
            }
        }
    };
    tokio::select! {
        result = inbound => result,
        result = outbound => result,
    }
}

// RFC 8656 §12.5. The webrtc-rs TURN client emits one padded ChannelData
// message or one STUN message per datagram. TLS preserves neither boundary.
fn frame_len(header: &[u8]) -> io::Result<usize> {
    let Some(&[kind, _, hi, lo]) = header.first_chunk::<4>() else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let len = usize::from(u16::from_be_bytes([hi, lo]));
    let total = match kind >> 6 {
        0 if len % 4 == 0 => 20 + len,
        1 => 4 + len.next_multiple_of(4),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    if total > MAX_PACKET {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(total)
}

async fn read_frame<'a>(
    reader: &mut (impl AsyncRead + Unpin),
    buf: &'a mut [u8],
) -> io::Result<&'a [u8]> {
    reader.read_exact(&mut buf[..4]).await?;
    let len = frame_len(buf)?;
    reader.read_exact(&mut buf[4..len]).await?;
    Ok(&buf[..len])
}

fn is_allocate(packet: &[u8]) -> bool {
    packet.starts_with(&[0, 3])
        && packet.get(4..8) == Some(&[0x21, 0x12, 0xa4, 0x42])
        && frame_len(packet).ok() == Some(packet.len())
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/turn_tls.rs"]
mod unit_tests;
