use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, bail};
use hook::Hook;
use session::Direction;

use crate::frame::Frame;
use crate::managed;
use crate::recorder;
use crate::targets::NetworkTargets;

const PACKET_CORRECT: i32 = 1;
const PACKET_NOT_CORRECT: i32 = 3;

const REJECTIONS_TO_LOG: u32 = 20;
const REJECTION_PREVIEW: usize = 48;

static LOGGED_REJECTIONS: AtomicU32 = AtomicU32::new(0);

/// `System.ArraySegment<byte>`. il2cpp passes the struct to `Deserialize` as a pointer to a copy.
#[derive(Clone, Copy)]
#[repr(C)]
struct ArraySegment {
    array: usize,
    offset: i32,
    count: i32,
}

type DeserializeFunction = unsafe extern "C" fn(usize, *const ArraySegment, usize, usize) -> i32;
type SerializeFunction = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> u8;

struct Capture {
    targets: NetworkTargets,
    deserialize: DeserializeFunction,
    serialize: SerializeFunction,
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();

pub fn install(targets: NetworkTargets) -> Result<()> {
    let deserialize_hook = unsafe { Hook::prepare(targets.deserialize as *const (), on_deserialize as *const ()) }
        .context("cannot hook NetPacket.Deserialize")?;
    let serialize_hook = unsafe { Hook::prepare(targets.serialize as *const (), on_serialize as *const ()) }
        .context("cannot hook NetPacket.Serialize")?;

    let capture = Capture {
        targets,
        deserialize: unsafe { mem::transmute::<*const (), DeserializeFunction>(deserialize_hook.original()) },
        serialize: unsafe { mem::transmute::<*const (), SerializeFunction>(serialize_hook.original()) },
    };

    if CAPTURE.set(capture).is_err() {
        bail!("the capture is installed already");
    }

    unsafe { deserialize_hook.enable() }.context("cannot hook NetPacket.Deserialize")?;
    unsafe { serialize_hook.enable() }.context("cannot hook NetPacket.Serialize")?;

    mem::forget(deserialize_hook);
    mem::forget(serialize_hook);

    Ok(())
}

unsafe extern "C" fn on_deserialize(packet: usize, segment: *const ArraySegment, cipher: usize, method: usize) -> i32 {
    let capture = CAPTURE.get().expect("the capture is set before its hooks are enabled");
    let received = unsafe { segment.read() };
    let status = unsafe { (capture.deserialize)(packet, segment, cipher, method) };

    observe(|| capture.observe_incoming(status, packet, received));

    status
}

unsafe extern "C" fn on_serialize(
    packet: usize,
    frame_stream: usize,
    body_stream: usize,
    cipher: usize,
    method: usize,
) -> u8 {
    let capture = CAPTURE.get().expect("the capture is set before its hooks are enabled");
    let is_serialized = unsafe { (capture.serialize)(packet, frame_stream, body_stream, cipher, method) };

    if is_serialized != 0 {
        observe(|| capture.observe_outgoing(packet, frame_stream, body_stream));
    }

    is_serialized
}

fn observe(record: impl FnOnce()) {
    if panic::catch_unwind(AssertUnwindSafe(record)).is_err() {
        recorder::count_unreadable();
    }
}

impl Capture {
    /// `Deserialize` deciphers the body in the receive buffer, so the frame there is plain once it returns.
    fn observe_incoming(&self, status: i32, packet: usize, segment: ArraySegment) {
        if status != PACKET_CORRECT && status != PACKET_NOT_CORRECT {
            return;
        }

        let cmd_id = unsafe { self.targets.packet.cmd_id(packet) };
        let bytes = unsafe { segment_bytes(segment) };

        match incoming_frame(status, cmd_id, bytes) {
            Ok(frame) => recorder::record(Direction::In, frame.cmd_id, frame.head, frame.body),
            Err(reason) => reject(Direction::In, &reason, cmd_id, bytes),
        }
    }

    /// The frame stream holds the body under the cipher, so the body comes from the stream it was written to.
    fn observe_outgoing(&self, packet: usize, frame_stream: usize, body_stream: usize) {
        let stream = &self.targets.stream;
        let cmd_id = unsafe { self.targets.packet.cmd_id(packet) };
        let frame_bytes = unsafe { stream.contents(frame_stream) };
        let body = unsafe { stream.contents(body_stream) };

        match outgoing_frame(cmd_id, frame_bytes, body) {
            Ok(frame) => recorder::record(Direction::Out, frame.cmd_id, frame.head, frame.body),
            Err(reason) => reject(Direction::Out, &reason, cmd_id, frame_bytes),
        }
    }
}

fn incoming_frame(status: i32, cmd_id: u16, bytes: Option<&[u8]>) -> Result<Frame<'_>, String> {
    if status == PACKET_NOT_CORRECT {
        return Err("Deserialize returned PACKET_NOT_CORRECT".to_owned());
    }

    let bytes = bytes.ok_or("the receive buffer is unreadable")?;
    let frame = Frame::parse(bytes).ok_or("the receive buffer does not start with a frame")?;

    matching_cmd_id(frame, cmd_id)
}

fn outgoing_frame<'a>(cmd_id: u16, frame_bytes: Option<&'a [u8]>, body: Option<&'a [u8]>) -> Result<Frame<'a>, String> {
    let frame_bytes = frame_bytes.ok_or("the frame stream is unreadable")?;
    let body = body.ok_or("the body stream is unreadable")?;
    let frame = Frame::parse(frame_bytes).ok_or("the frame stream does not hold a frame")?;

    if frame.body.len() != body.len() {
        return Err(format!(
            "the frame body has {} bytes and the body stream {}",
            frame.body.len(),
            body.len()
        ));
    }

    matching_cmd_id(Frame { body, ..frame }, cmd_id)
}

fn matching_cmd_id(frame: Frame<'_>, cmd_id: u16) -> Result<Frame<'_>, String> {
    if frame.cmd_id != cmd_id {
        return Err(format!(
            "the frame names cmd {} and NetPacket._CmdID {cmd_id}",
            frame.cmd_id
        ));
    }

    Ok(frame)
}

fn reject(direction: Direction, reason: &str, cmd_id: u16, bytes: Option<&[u8]>) {
    recorder::count_unreadable();

    if LOGGED_REJECTIONS.fetch_add(1, Ordering::Relaxed) >= REJECTIONS_TO_LOG {
        return;
    }

    let bytes = bytes.unwrap_or_default();
    let preview = &bytes[..bytes.len().min(REJECTION_PREVIEW)];

    log::warn!(
        "a {direction:?} packet is not recorded, {reason}; NetPacket._CmdID {cmd_id}, {} bytes starting {preview:02X?}",
        bytes.len()
    );
}

unsafe fn segment_bytes<'a>(segment: ArraySegment) -> Option<&'a [u8]> {
    let array = unsafe { managed::byte_array(segment.array) }?;
    let start = usize::try_from(segment.offset).ok()?;
    let count = usize::try_from(segment.count).ok()?;

    array.get(start..start.checked_add(count)?)
}
