//! Cât procesor costă fiecare etapă a vocii, la viteza reală a vorbirii:
//! `cargo run --release -p natrix-voice --example cost`
//!
//! Procentele sunt dintr-un singur nucleu, cât vorbești continuu.

use natrix_audio::VoiceBus;
use natrix_protocol::voice::VOICE_FRAME;
use natrix_voice::VoiceControls;
use natrix_voice::capture::fake_speech;
use natrix_voice::codec::{DEFAULT_BITRATE, VoiceDecoder, VoiceEncoder};
use natrix_voice::process::{Agc, Processor, measure_echo};
use std::time::Instant;

const FRAMES: usize = 3_000; // un minut de voce

fn main() {
    let speech = fake_speech();
    let frames: Vec<[f32; VOICE_FRAME]> = (0..FRAMES)
        // Doar partea vorbită a ciclului de 4 s.
        .map(|n| std::array::from_fn(|i| speech(((n % 115) * VOICE_FRAME + i) as u64)))
        .collect();
    let report = |name: &str, start: Instant| {
        let us = start.elapsed().as_secs_f64() * 1e6 / FRAMES as f64;
        println!("{name:<28} {us:6.1} µs / 20 ms = {:.2}% CPU", us / 200.0);
    };

    let controls = VoiceControls::default();
    let run = |name: &str| {
        let mut p = Processor::new(VoiceBus::default());
        let mut input = frames.clone();
        let start = Instant::now();
        for f in &mut input {
            p.process(f, &controls);
        }
        report(name, start);
    };
    run("trece-sus");
    controls.set_noise_suppression(true);
    run("trece-sus + zgomot (RNNoise)");

    let (mut agc, mut input) = (Agc::default(), frames.clone());
    let start = Instant::now();
    for f in &mut input {
        agc.process(f, true);
    }
    report("AGC", start);

    let start = Instant::now();
    measure_echo(&frames);
    report("anularea ecoului (AEC3)", start);

    let mut encoder = VoiceEncoder::new(DEFAULT_BITRATE).expect("encoder");
    let mut packets = Vec::with_capacity(FRAMES);
    let start = Instant::now();
    for f in &frames {
        let mut buf = [0u8; 500];
        if let Some(n) = encoder.encode(f, &mut buf) {
            packets.push(buf[..n].to_vec());
        }
    }
    report("codare Opus", start);

    let mut decoder = VoiceDecoder::new().expect("decoder");
    let mut out = [0.0; VOICE_FRAME];
    let start = Instant::now();
    for p in &packets {
        decoder.decode(p, &mut out);
    }
    report("decodare Opus (per vorbitor)", start);
}
