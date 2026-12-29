//! The microphone's chunks reach their handler in the order of capture.
#![cfg(feature = "audio")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::FutureExt as _;
use untype_core::transcription_session_types::AudioSourceEventHandlers;
use untype_mac::av_foundation_audio_source::deliver_in_order;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chunks_that_come_together_keep_their_order() {
    let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
    let seen = heard.clone();
    let handlers = AudioSourceEventHandlers::new(
        Arc::new(move |pcm: Bytes| {
            let seen = seen.clone();
            async move {
                // The first one takes longest, as after a stall.
                tokio::time::sleep(Duration::from_millis(if pcm[0] == 0 { 30 } else { 0 })).await;
                seen.lock().unwrap().push(pcm[0]);
            }
            .boxed()
        }),
        Arc::new(|_| async {}.boxed()),
        Arc::new(|| async {}.boxed()),
    );
    let (send, receive) = tokio::sync::mpsc::unbounded_channel();
    let delivery = tokio::spawn(deliver_in_order(receive, handlers));
    for number in 0..200 {
        send.send(Ok((Bytes::from(vec![number]), 0.0))).unwrap();
    }
    drop(send);
    delivery.await.unwrap();
    assert_eq!(*heard.lock().unwrap(), (0..200).collect::<Vec<u8>>());
}
