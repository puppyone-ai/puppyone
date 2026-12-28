use super::*;
use core::prelude::v1::test;
use flate2::{Compress, FlushCompress};

fn deflate_sync(comp: &mut Compress, raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; raw.len() + 64];
    let before = comp.total_out();
    comp.compress(raw, &mut out, FlushCompress::Sync).unwrap();
    out.truncate((comp.total_out() - before) as usize);
    out
}

/// The latest frame and a wake, like desktop's frame slot.
#[derive(Clone)]
struct TestSlot(
    Arc<Mutex<Option<super::super::ScreenFrame>>>,
    async_channel::Sender<()>,
);
impl TestSlot {
    fn pair() -> (Self, async_channel::Receiver<()>) {
        let (wake, rx) = async_channel::bounded(1);
        (Self(Arc::default(), wake), rx)
    }
}
impl FrameSink for TestSlot {
    fn publish(&self, frame: super::super::ScreenFrame) {
        *self.0.lock().unwrap() = Some(frame);
        let _ = self.1.try_send(());
    }
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    struct ThreadWaker(std::thread::Thread);
    impl std::task::Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => return out,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

#[test]
fn rfb_session_handles_continuous_updates_fence_tight_cursor_zrle_copyrect_resize_and_input() {
    let (client_sock, server_sock) = ScreenSocket::pair();
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (slot, wake_rx) = TestSlot::pair();

    let server = std::thread::spawn(move || {
        block_on(async move {
            // Fragmented greeting across 2 WebSocket frames.
            server_sock.send(b"RFB 00".to_vec()).await.unwrap();
            server_sock.send(b"3.008\n".to_vec()).await.unwrap();
            assert_eq!(server_sock.recv().await.unwrap(), b"RFB 003.008\n");

            // Security types: [1 (None)] -> SecurityResult 0.
            server_sock.send(vec![1, 1]).await.unwrap();
            assert_eq!(server_sock.recv().await.unwrap(), vec![1]);
            server_sock.send(0u32.to_be_bytes().to_vec()).await.unwrap();

            // ClientInit (shared = 1) -> ServerInit (4x2 desktop named "po").
            assert_eq!(server_sock.recv().await.unwrap(), vec![1]);
            let mut init = Vec::new();
            init.extend_from_slice(&4u16.to_be_bytes());
            init.extend_from_slice(&2u16.to_be_bytes());
            init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
            init.extend_from_slice(&2u32.to_be_bytes());
            init.extend_from_slice(b"po");
            server_sock.send(init).await.unwrap();

            // Receive SetPixelFormat + SetEncodings + initial FramebufferUpdateRequest.
            let setup = server_sock.recv().await.unwrap();
            assert_eq!(setup[0], 0);
            for enc in [ENC_TIGHT, ENC_CONTINUOUS_UPDATES, ENC_FENCE, ENC_CURSOR] {
                assert!(
                    setup.windows(4).any(|w| w == enc.to_be_bytes()),
                    "SetEncodings must advertise {enc}"
                );
            }

            // Announce ContinuousUpdates support (server message 150) + Fence request (248).
            server_sock.send(vec![150]).await.unwrap();
            let enable_cu = server_sock.recv().await.unwrap();
            assert_eq!(enable_cu, vec![150, 1, 0, 0, 0, 0, 0, 4, 0, 2]);

            let mut fence_req = vec![248, 0, 0, 0];
            fence_req.extend_from_slice(&(FENCE_FLAG_REQUEST | 0x01).to_be_bytes());
            fence_req.push(2);
            fence_req.extend_from_slice(b"ok");
            server_sock.send(fence_req).await.unwrap();
            let fence_reply = server_sock.recv().await.unwrap();
            assert_eq!(fence_reply[0], 248);
            assert_eq!(
                u32::from_be_bytes(fence_reply[4..8].try_into().unwrap()),
                0x01
            );
            assert_eq!(&fence_reply[8..], &[2, b'o', b'k']);

            // Send ServerCutText (ignored), then ExtendedDesktopSize + Cursor + Tight Fill + ZRLE + CopyRect.
            let mut cut = vec![3, 0, 0, 0];
            cut.extend_from_slice(&6u32.to_be_bytes());
            cut.extend_from_slice(b"secret");
            server_sock.send(cut).await.unwrap();

            let mut zrle_comp = Compress::new(flate2::Compression::default(), true);
            let zrle_tile = deflate_sync(&mut zrle_comp, &[1, 0x11, 0x22, 0x33]);

            let mut update = vec![0, 0];
            update.extend_from_slice(&5u16.to_be_bytes());
            // Rect 1: ExtendedDesktopSize (4x2, screen id = 7, flags = 0).
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&4u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&ENC_EXTENDED_DESKTOP_SIZE.to_be_bytes());
            update.extend_from_slice(&[1, 0, 0, 0]);
            update.extend_from_slice(&7u32.to_be_bytes());
            update.extend_from_slice(&[0; 8]);
            update.extend_from_slice(&0u32.to_be_bytes());
            // Rect 2: Cursor pseudo-encoding (-239) with non-byte-aligned width 9x2 (76 bytes).
            update.extend_from_slice(&1u16.to_be_bytes());
            update.extend_from_slice(&1u16.to_be_bytes());
            update.extend_from_slice(&9u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&ENC_CURSOR.to_be_bytes());
            update.extend_from_slice(&[0xaa; 76]);
            // Rect 3: Tight Fill at (0, 0, 2, 2).
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&ENC_TIGHT.to_be_bytes());
            update.extend_from_slice(&[0x80, 0x44, 0x55, 0x66]);
            // Rect 4: ZRLE solid at (0, 0, 2, 2) with CPIXEL [0x11, 0x22, 0x33].
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&ENC_ZRLE.to_be_bytes());
            update.extend_from_slice(&(zrle_tile.len() as u32).to_be_bytes());
            update.extend_from_slice(&zrle_tile);
            // Rect 5: CopyRect from (0, 0) to (2, 0, 2, 2).
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&ENC_COPY_RECT.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            server_sock.send(update).await.unwrap();

            // Because ContinuousUpdates is active, client does NOT send a lockstep
            // FramebufferUpdateRequest; the next packets are directly client commands!
            let resize_pkt = server_sock.recv().await.unwrap();
            assert_eq!(resize_pkt[0], 251);
            let ptr_pkt = server_sock.recv().await.unwrap();
            assert_eq!(ptr_pkt, vec![5, 1, 0, 3, 0, 1]);
            let key_pkt = server_sock.recv().await.unwrap();
            assert_eq!(key_pkt, vec![4, 1, 0, 0, 0, 0, 0, b'a']);
        })
    });

    block_on(async move {
        let connected = Arc::new(Mutex::new(false));
        let flag = connected.clone();
        let session_task = std::thread::spawn(move || {
            block_on(run_session(
                client_sock,
                cmd_rx,
                move || *flag.lock().unwrap() = true,
                slot.clone(),
            ))
        });

        wake_rx.recv().await.unwrap();
        assert!(*connected.lock().unwrap());
        cmd_tx
            .send(ScreenCommand::Resize {
                width: 1281,
                height: 721,
            })
            .await
            .unwrap();
        cmd_tx
            .send(ScreenCommand::Pointer {
                mask: 1,
                x: 3,
                y: 1,
            })
            .await
            .unwrap();
        cmd_tx
            .send(ScreenCommand::Key {
                down: true,
                keysym: u32::from(b'a'),
            })
            .await
            .unwrap();
        server.join().unwrap();
        cmd_tx.close();
        let _ = session_task.join().unwrap();
    });
}

#[tokio::test(start_paused = true)]
async fn the_first_picture_deadline_includes_handshake_but_excludes_static_desktops() {
    use std::time::Duration;
    for state in 0..=2 {
        let (client, server) = ScreenSocket::pair();
        let (frames, wake) = TestSlot::pair();
        let (_keep, rx) = async_channel::bounded(1);
        let (connected, ready) = tokio::sync::oneshot::channel();
        let player = tokio::spawn(run_session(
            client,
            rx,
            move || {
                let _ = connected.send(());
            },
            frames,
        ));
        tokio::task::yield_now().await;
        if state > 0 {
            let mut greeting = b"RFB 003.008\n".to_vec();
            greeting.extend([1, 1, 0, 0, 0, 0, 0, 1, 0, 1]);
            greeting.extend([0; 20]);
            server.send(greeting).await.unwrap();
            ready.await.unwrap();
            if state == 2 {
                server
                    .send(vec![
                        0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 78, 80, 88, 0,
                    ])
                    .await
                    .unwrap();
                wake.recv().await.unwrap();
            }
        }
        tokio::time::advance(Duration::from_secs(13)).await;
        tokio::task::yield_now().await;
        if state == 2 {
            assert!(!player.is_finished());
            player.abort();
            assert!(player.await.unwrap_err().is_cancelled());
        } else {
            assert!(player.is_finished(), "blank state {state}");
            assert_eq!(player.await.unwrap(), Err(TransportError::Protocol));
        }
    }
}
