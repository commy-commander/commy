use commy_voiceprint::VoicePrinter;

fn main() {
    let mut printer = VoicePrinter::new();
    let second: Vec<f32> = (0..16_000).map(|i| ((i as f32 * 0.031).sin() + (i as f32 * 0.17).sin()) * 0.1).collect();
    printer.embed(&second);
    let started = std::time::Instant::now();
    let runs = 30;
    for _ in 0..runs {
        printer.embed(&second);
    }
    println!("{:.1} ms per one-second print", started.elapsed().as_secs_f64() * 1000.0 / runs as f64);
}
