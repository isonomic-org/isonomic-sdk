// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What one frame can cost its reader. A frame is at most 1 MiB, and
//! anyone who can reach the socket chooses what fills it. The reader
//! must not take time that grows faster than the frame, and must not
//! hold memory beyond a fixed multiple of it: an engine reads frames
//! from every app at once.
//!
//! This file holds one test, alone in its binary: it counts every
//! allocation of the process.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::MAX_FRAME_BYTES;

/// The system allocator, counting the bytes held now and the most held.
struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn took(bytes: usize) {
    let held = HELD.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(held, Relaxed);
}

// SAFETY: every call goes to the system allocator unchanged; the
// counters only watch.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        took(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        System.dealloc(pointer, layout)
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        match size.checked_sub(layout.size()) {
            Some(more) => took(more),
            None => drop(HELD.fetch_sub(layout.size() - size, Relaxed)),
        }
        System.realloc(pointer, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most a reader may hold while reading a frame, as a multiple of
/// the frame. What a value costs depends on how the JSON library is
/// built. Built for this crate alone, the worst shape found is a list
/// of objects of one empty key in an app's payload, at 106 times; built
/// with the whole workspace, whose other crates ask the library to keep
/// key order, it is lists fifty deep, at 141 times. The payload is held
/// twice while the request's keys are sorted out. So a whole frame can
/// hold some 150 MiB for a moment; the bound keeps that from growing
/// unseen.
const MOST_HELD: usize = 160;

/// One hostile shape: what stands before, what repeats, what ends it.
struct Shape {
    name: &'static str,
    from_client: bool,
    before: String,
    unit: &'static str,
    after: &'static str,
    /// Whether the frame is a sound message, so it is read whole.
    sound: bool,
}

impl Shape {
    /// The shape filled to at most `size` bytes.
    fn frame(&self, size: usize) -> String {
        let room = size - self.before.len() - self.after.len();
        let mut frame = String::with_capacity(size);
        frame.push_str(&self.before);
        for _ in 0..room / self.unit.len() {
            frame.push_str(self.unit);
        }
        if self.unit.ends_with(',') {
            frame.pop();
        }
        frame.push_str(self.after);
        assert!(
            frame.len() <= size && frame.len() > size - 64,
            "{}",
            self.name
        );
        frame
    }
}

fn request(method: &str, params: &str) -> String {
    format!(r#"{{"type":"request","id":9,"method":"{method}","params":{params}"#)
}

fn response(result: &str) -> String {
    format!(r#"{{"type":"response","id":9,"result":{result}"#)
}

fn shapes() -> Vec<Shape> {
    let client = |name, before: String, unit, after, sound| Shape {
        name,
        from_client: true,
        before,
        unit,
        after,
        sound,
    };
    let engine = |name, before: String, unit, after| Shape {
        name,
        from_client: false,
        before,
        unit,
        after,
        sound: true,
    };
    let data = |open: &str| request("events.publish", &format!(r#"{{"topic":"t","data":{open}"#));
    let query = |open: &str| request("sql.query", &format!(r#"{{"sql":"s","params":{open}"#));
    let nest = "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]],";
    vec![
        // Numbers of a million digits, where a number or anything goes.
        client(
            "a whole number of a million digits",
            data("1"),
            "7",
            "}}",
            false,
        ),
        client(
            "a fraction of a million digits",
            data("0."),
            "7",
            "}}",
            true,
        ),
        client(
            "a fraction with an exponent",
            data("0."),
            "7",
            "e-9}}",
            true,
        ),
        client(
            "a million zeros before a digit",
            data("0."),
            "0",
            "1}}",
            true,
        ),
        client(
            "a parameter of a million digits",
            query("[0."),
            "7",
            "]}}",
            true,
        ),
        client(
            "a temperature of a million digits",
            request("models.stream", r#"{"messages":[],"temperature":0."#),
            "7",
            "}}",
            true,
        ),
        client(
            "an id of a million digits",
            r#"{"type":"request","method":"system.status","id":"#.into(),
            "7",
            "}",
            false,
        ),
        // As many small values as a frame holds.
        client("empty lists in a payload", data("["), "[],", "]}}", true),
        client("digits in a payload", data("["), "0,", "]}}", true),
        client("empty objects in a payload", data("["), "{},", "]}}", true),
        client(
            "empty strings in a payload",
            data("["),
            "\"\",",
            "]}}",
            true,
        ),
        client(
            "lists fifty deep in a payload",
            data("["),
            nest,
            "]}}",
            true,
        ),
        client(
            "objects of one key in a payload",
            data("["),
            "{\"\":0},",
            "]}}",
            true,
        ),
        client(
            "objects of one list in a payload",
            data("["),
            "{\"\":[]},",
            "]}}",
            true,
        ),
        client(
            "lists of one digit in a payload",
            data("["),
            "[0],",
            "]}}",
            true,
        ),
        client("a string of escapes", data("\""), "\\u0041", "\"}}", true),
        client("number parameters", query("["), "0,", "]}}", true),
        client("null parameters", query("["), "null,", "]}}", true),
        client("empty text parameters", query("["), "\"\",", "]}}", true),
        client(
            "empty bytes parameters",
            query("["),
            "{\"bytes\":\"\"},",
            "]}}",
            true,
        ),
        client(
            "empty statements",
            request("sql.batch", r#"{"statements":["#),
            "{\"sql\":\"\"},",
            "]}}",
            true,
        ),
        client(
            "empty inputs to embed",
            request("models.embed", r#"{"input":["#),
            "\"\",",
            "]}}",
            true,
        ),
        client(
            "empty topics",
            request("events.subscribe", r#"{"topics":["#),
            "\"\",",
            "]}}",
            true,
        ),
        client(
            "kits of one letter",
            request(
                "apps.grant",
                r#"{"manifest":{"id":"a.b.c","name":"n","version":"1.0.0","icon":"i","capabilities":{"agents":{"kits":["#,
            ),
            "\"k\",",
            "]}}}}}",
            true,
        ),
        // Keys nobody knows, and the envelope's own keys over and over.
        client(
            "unknown keys",
            request("blobs.info", r#"{"handle":"h","#),
            "\"\":0,",
            "}}",
            true,
        ),
        client(
            "the id named over and over",
            r#"{"type":"request","method":"system.status","#.into(),
            "\"id\":9,",
            "}",
            false,
        ),
        // What an engine can answer.
        engine(
            "empty rows",
            response(r#"{"rows":{"columns":[],"rows":["#),
            "[],",
            "]}}}",
        ),
        engine(
            "empty vectors",
            response(r#"{"embeddings":{"model":"m","vectors":["#),
            "[],",
            "]}}}",
        ),
        engine(
            "one vector of digits",
            response(r#"{"embeddings":{"model":"m","vectors":[["#),
            "0,",
            "]]}}}",
        ),
        engine(
            "empty log lines",
            response(r#"{"logs":{"service":"m","lines":["#),
            "\"\",",
            "]}}}",
        ),
        engine(
            "an unknown number of a million digits",
            response(r#"{"logs":{"service":"m","lines":[],"zz":0."#),
            "7",
            "}}}",
        ),
    ]
}

/// Reads the frame; says how long it took, the most memory held beyond
/// what was held before, and whether it was read as a message.
fn read(shape: &Shape, frame: &str) -> (Duration, usize, bool) {
    let before = HELD.load(Relaxed);
    PEAK.store(before, Relaxed);
    let start = Instant::now();
    let message = if shape.from_client {
        matches!(decode_client(frame.as_bytes()), FromClient::Message(_))
    } else {
        matches!(decode_server(frame.as_bytes()), FromServer::Message(_))
    };
    let taken = start.elapsed();
    (taken, PEAK.load(Relaxed).saturating_sub(before), message)
}

/// Thirty-one shapes a frame can be filled with (numbers of a million
/// digits, as many empty values as fit of every kind a call takes,
/// lists fifty deep, objects of one key, escapes, keys nobody knows,
/// the id over and over, and what an engine can answer), each at a
/// sixteenth of a frame and at a whole one. The whole frame takes time
/// in proportion to the small one, not with the square; reading it
/// never holds more than 160 times the frame; and each sound shape is
/// read as a message, so the cost measured is that of reading it whole.
#[test]
fn a_frame_filled_with_any_shape_costs_time_and_memory_in_proportion_to_its_size() {
    let small_size = MAX_FRAME_BYTES / 16;
    for shape in shapes() {
        let small = shape.frame(small_size);
        let large = shape.frame(MAX_FRAME_BYTES);

        // The best of three: a busy machine slows a run, never speeds it.
        let base = (0..3).map(|_| read(&shape, &small).0).min().unwrap();
        let allowed = (base * 80).max(Duration::from_millis(250));
        let mut taken = Duration::MAX;
        for _ in 0..3 {
            let (time, held, message) = read(&shape, &large);
            assert_eq!(message, shape.sound, "{}", shape.name);
            assert!(
                held <= MOST_HELD * large.len(),
                "{}: {held} bytes held to read {} bytes",
                shape.name,
                large.len()
            );
            taken = taken.min(time);
            if taken <= allowed {
                break;
            }
        }
        assert!(
            taken <= allowed,
            "{}: {taken:?} for a whole frame against {base:?} for a sixteenth",
            shape.name
        );
    }
}
