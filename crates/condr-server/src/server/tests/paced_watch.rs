//! A watch that keeps one update on its way (ADR 0115). The one here answers a Tasks watch
//! with the Session's sequence, so each update says which change it was made after.

use super::*;
use crate::client_writer::ClientWriterReceiver;
use crate::server::paced_watch::PacedWatch;
use condr_core::protocol::{
    EncodedPayload, Reply, Request, Responder, TaskCall, TaskRequest, TaskUpdate,
};

type State = Arc<Mutex<RuntimeState>>;

fn state() -> State {
    let endpoint = test_endpoint();
    Arc::new(Mutex::new(RuntimeState::new(
        endpoint.as_local_path().unwrap(),
    )))
}

/// Opens the watch `id` and sends its first state.
fn open(state: &State, writer: &ClientWriter, id: u64) -> PacedWatch<TaskUpdate> {
    let responder = Responder::call(id, Arc::new(writer.clone()));
    let TaskCall::WatchTasks((), watch) = TaskRequest::WatchTasks(()).into_call(responder) else {
        unreachable!("a request is served as its own method");
    };
    let watch = PacedWatch::new(state, watch, |state| {
        let update = TaskUpdate::Removed(condr_core::TaskId::from_u128(state.sequence.into()));
        (update, false)
    });
    watch.changed(&state.lock().unwrap());
    watch
}

/// One change to the state, told to the watch under the same lock, and its sequence.
fn change(state: &State, watch: &PacedWatch<TaskUpdate>) -> u64 {
    let mut state = state.lock().unwrap();
    state.publish_background(SessionEvent::Omitted);
    watch.changed(&state);
    state.sequence
}

/// What the Client reads of a Reply: the watch it is for and the sequence of its update,
/// `None` for the final one.
fn read(message: ServerMessage) -> (u64, Option<u64>) {
    let ServerMessage::Reply(Reply { id, outcome, more }) = message else {
        panic!("a watch is answered with Replies: {message:?}");
    };
    if !more {
        assert_eq!(outcome, Ok(EncodedPayload::default()));
        return (id, None);
    }
    match Request::from(TaskRequest::WatchTasks(())).answer(id, outcome) {
        Answer::WatchTasks {
            outcome: Ok(TaskUpdate::Removed(task)),
            ..
        } => {
            let sequence = u128::from_be_bytes(*task.as_bytes());
            (id, Some(sequence.try_into().unwrap()))
        }
        other => panic!("not the update sent: {other:?}"),
    }
}

/// Writes the next message as the connection's writer thread does; `None` for one of the
/// test's own.
fn write_next(receiver: &ClientWriterReceiver) -> Option<(u64, Option<u64>)> {
    let decode = |data: Vec<u8>| {
        condr_core::protocol::read_message::<_, ServerMessage>(&mut data.as_slice()).unwrap()
    };
    match receiver.recv().expect("the connection is open") {
        ClientWriteItem::ReliableThen { data, written } => {
            let message = read(decode(data));
            (written.0)();
            Some(message)
        }
        ClientWriteItem::Reliable(data) if data == MARK => None,
        ClientWriteItem::Reliable(data) => Some(read(decode(data))),
        other => panic!("unexpected {other:?}"),
    }
}

/// A message of the test's own: what is written before it was queued before it.
const MARK: &[u8] = b"mark";

/// Everything queued by now, written in order.
fn write_queued(writer: &ClientWriter, receiver: &ClientWriterReceiver) -> Vec<(u64, Option<u64>)> {
    writer.send_reliable(MARK.to_vec()).unwrap();
    std::iter::from_fn(|| write_next(receiver)).collect()
}

#[test]
fn a_slow_writer_has_one_update_queued_and_then_the_last_state() {
    let state = state();
    let (writer, receiver) = ClientWriter::channel();
    let watch = open(&state, &writer, 3);
    for _ in 0..1_000 {
        change(&state, &watch);
    }
    let last = change(&state, &watch);

    assert_eq!(
        write_queued(&writer, &receiver),
        [(3, Some(0))],
        "one update, whatever came after it"
    );
    assert_eq!(write_queued(&writer, &receiver), [(3, Some(last))]);
    assert_eq!(
        write_queued(&writer, &receiver),
        [],
        "nothing changed since"
    );
    watch.into_watch().forget();
}

#[test]
fn a_writer_that_keeps_up_gets_each_update() {
    let state = state();
    let (writer, receiver) = ClientWriter::channel();
    let watch = open(&state, &writer, 3);
    assert_eq!(write_queued(&writer, &receiver), [(3, Some(0))]);
    for _ in 0..3 {
        let sequence = change(&state, &watch);
        assert_eq!(write_queued(&writer, &receiver), [(3, Some(sequence))]);
    }
    watch.into_watch().forget();
}

/// The writer reports each write under the state's lock while other threads change the
/// state and queue under it: neither may wait for the other for good.
#[test]
fn a_writer_reporting_and_threads_changing_the_state_never_deadlock() {
    const CHANGES: u64 = 2_000;
    let state = state();
    let (writer, receiver) = ClientWriter::channel();
    let watch = Arc::new(open(&state, &writer, 3));
    let changers = [(); 2].map(|()| {
        let (state, watch) = (Arc::clone(&state), Arc::clone(&watch));
        thread::spawn(move || {
            for _ in 0..CHANGES {
                change(&state, &watch);
            }
        })
    });
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        while write_next(&receiver) != Some((3, Some(2 * CHANGES))) {}
        let _ = done.send(());
    });
    finished
        .recv_timeout(Duration::from_secs(60))
        .expect("the last state is written");
    for changer in changers {
        changer.join().unwrap();
    }
    assert!(watch.is_open());
}

/// A lag takes the update on its way with it, so the watch says no more, a later one having
/// a gap before it; the Client's Cancel still ends it, and the watch it opens in its place
/// after the Bootstrap starts whole and goes on (ADR 0104).
#[test]
fn a_lag_silences_the_watch_and_the_one_opened_again_goes_on() {
    let state = state();
    let (writer, receiver) = ClientWriter::channel_with_lag_notice(MARK.to_vec());
    let lost = open(&state, &writer, 3);
    while writer.send_reliable(MARK.to_vec()).is_ok() {}
    change(&state, &lost);
    assert_eq!(write_next(&receiver), None, "only the lag notice is left");

    writer.resume_after_lag();
    let sequence = change(&state, &lost);
    assert_eq!(write_queued(&writer, &receiver), []);

    assert_eq!(lost.id(), Some(3));
    lost.into_watch().end();
    let watch = open(&state, &writer, 4);
    assert_eq!(
        write_queued(&writer, &receiver),
        [(3, None), (4, Some(sequence))]
    );
    let sequence = change(&state, &watch);
    assert_eq!(write_queued(&writer, &receiver), [(4, Some(sequence))]);
    watch.into_watch().forget();
}

/// The lag comes while the writer holds the update: it is written, so nothing is lost and
/// the watch goes on once the queue takes messages again.
#[test]
fn a_lag_during_the_write_loses_the_watch_nothing() {
    let state = state();
    let (writer, receiver) = ClientWriter::channel_with_lag_notice(MARK.to_vec());
    let watch = open(&state, &writer, 3);
    let Some(ClientWriteItem::ReliableThen { written, .. }) = receiver.recv() else {
        panic!("the first state is queued");
    };
    while writer.send_reliable(MARK.to_vec()).is_ok() {}
    (written.0)();
    assert_eq!(write_next(&receiver), None, "only the lag notice is left");

    writer.resume_after_lag();
    let sequence = change(&state, &watch);
    assert_eq!(write_queued(&writer, &receiver), [(3, Some(sequence))]);
    watch.into_watch().forget();
}

#[test]
fn a_closed_connection_leaves_nothing_of_its_watch() {
    let state = state();
    let (writer, receiver) = ClientWriter::channel();
    let watch = open(&state, &writer, 3);
    receiver.close();
    change(&state, &watch);
    watch.into_watch().forget();
    assert_eq!(Arc::weak_count(&state), 0, "no callback is left behind");
    drop(writer);
    assert!(receiver.recv().is_none());
}

/// Over a real connection, whose writer thread is the one that reports.
#[test]
fn the_connections_writer_asks_for_the_next_update() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let writer = {
        let session_id = handle.state.lock().unwrap().session_id;
        subscribe(&mut stream, session_id, 0);
        let state = handle.state.lock().unwrap();
        state.subscribers.values().next().unwrap().writer.clone()
    };
    let watch = open(&handle.state, &writer, 3);
    for _ in 0..50 {
        change(&handle.state, &watch);
    }
    let last = Some(change(&handle.state, &watch));
    let mut updates = Vec::new();
    while updates.last() != Some(&last) {
        let reply = wait_for_message(&mut stream, |message| {
            matches!(message, ServerMessage::Reply(_))
        });
        updates.push(read(reply).1);
    }
    assert!(updates.is_sorted(), "{updates:?}");

    watch.into_watch().forget();
    drop(writer);
    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}
