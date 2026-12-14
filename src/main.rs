const USAGE: &str = "speako: Kokoro text to speech

speako say [opts] [TEXT...]      speak TEXT (or stdin) into a wav
    -o FILE      output wav (default speako.wav)
    -v VOICE     af_heart, am_michael, bf_emma or a voice .bin (default af_heart)
    -s SPEED     default 1.0
    -p PHONEMES  speak a Kokoro phoneme string instead of text
    --g2p        print each word's phonemes and source instead of speaking (not logged)
speako g2p                       stdin lines to phoneme chunks, tab separated
speako rules check [FILE]        lint the rules file; exit 1 on problems
speako rules add WORD IPA [WHEN] [NOTE]
                                 validate and append a rule
speako paths                     config, weights, rules and log locations

Common: -w DIR weights dir, -t N threads (0 = P-cores).";

use speako::Config;
use speako::rules::{self, Rules};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::exit;

struct Args {
    opts: Vec<(String, String)>,
    flags: Vec<String>,
    rest: Vec<String>,
}

impl Args {
    fn parse(args: impl Iterator<Item = String>) -> Args {
        let mut a = Args { opts: Vec::new(), flags: Vec::new(), rest: Vec::new() };
        let mut it = args.peekable();
        while let Some(x) = it.next() {
            match x.as_str() {
                "-w" | "-t" | "-v" | "-s" | "-o" | "-p" => match it.next() {
                    Some(v) => a.opts.push((x, v)),
                    None => die(&format!("{x} needs a value")),
                },
                "--g2p" | "-h" | "--help" => a.flags.push(x),
                "--" => a.rest.extend(it.by_ref()),
                _ => a.rest.push(x),
            }
        }
        a
    }
    fn opt(&self, k: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn flag(&self, k: &str) -> bool {
        self.flags.iter().any(|f| f == k)
    }
}

fn die(msg: &str) -> ! {
    eprintln!("speako: {msg}");
    exit(2)
}

fn main() {
    let mut argv = std::env::args().skip(1);
    let cmd = argv.next().unwrap_or_default();
    let args = Args::parse(argv);
    let mut config = Config::load();
    if let Some(w) = args.opt("-w") {
        config.weights_dir = PathBuf::from(w);
    }
    if args.flag("-h") || args.flag("--help") || matches!(cmd.as_str(), "-h" | "--help" | "help") {
        println!("{USAGE}");
        return;
    }
    match cmd.as_str() {
        "say" => say(&config, &args),
        "g2p" => g2p(&config, &args),
        "rules" => rules_cmd(&config, &args),
        "paths" => paths(&config),
        _ => {
            eprintln!("{USAGE}");
            exit(2)
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn load(config: &Config, args: &Args) -> speako::Tts {
    let threads = args.opt("-t").map_or(0, |t| t.parse().unwrap_or_else(|_| die("-t takes a number")));
    speako::Tts::from_config(config, speako::Pool::new(threads)).unwrap_or_else(|e| die(&format!("loading: {e}")))
}

fn input_text(args: &Args) -> String {
    if !args.rest.is_empty() {
        return args.rest.join(" ");
    }
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap_or_else(|e| die(&format!("stdin: {e}")));
    s
}

#[cfg(target_arch = "x86_64")]
fn say(config: &Config, args: &Args) {
    use speako::{SAMPLE_RATE, Voice};
    use std::time::Instant;
    if args.flag("--g2p") {
        let tts = load(config, args).with_log(None);
        let text = input_text(args);
        println!("word\ttag\tsource\tdetail\tphonemes\talternatives");
        for w in tts.words(&text).iter().filter(|w| w.kind() != "punct") {
            println!("{}\t{}\t{}\t{}\t{}\t{}", w.text, w.tag, w.kind(), w.source, w.phonemes, w.alternatives.join("|"));
        }
        for c in tts.phonemize(&text) {
            println!("chunk\t{c}");
        }
        return;
    }
    let t0 = Instant::now();
    let tts = load(config, args);
    let v = args.opt("-v").unwrap_or("af_heart");
    let voice = Voice::builtin(v)
        .map(Ok)
        .unwrap_or_else(|| Voice::from_file(Path::new(v)))
        .unwrap_or_else(|e| die(&format!("voice {v}: {e}")));
    let speed: f32 = args.opt("-s").map_or(1.0, |s| s.parse().unwrap_or_else(|_| die("-s takes a number")));
    eprintln!("load\t{:.2}s", t0.elapsed().as_secs_f64());
    let t = Instant::now();
    let audio = match args.opt("-p") {
        Some(ps) => tts.synthesize(ps, &voice, speed),
        None => tts.speak(&input_text(args), &voice, speed).flatten().collect(),
    };
    let secs = audio.len() as f64 / SAMPLE_RATE as f64;
    let took = t.elapsed().as_secs_f64();
    eprintln!("synth\t{took:.2}s\taudio {secs:.2}s\trtf {:.3}", took / secs.max(1e-9));
    let out = args.opt("-o").unwrap_or("speako.wav");
    write_wav(out, &audio, SAMPLE_RATE as u32).unwrap_or_else(|e| die(&format!("{out}: {e}")));
    println!("{out}");
}

#[cfg(target_arch = "x86_64")]
fn g2p(config: &Config, args: &Args) {
    use std::io::BufRead;
    let tts = load(config, args);
    for line in std::io::stdin().lock().lines() {
        println!("{}", tts.phonemize(&line.unwrap_or_default()).join("\t"));
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn say(_: &Config, _: &Args) {
    die("text to speech needs x86-64")
}

#[cfg(not(target_arch = "x86_64"))]
fn g2p(_: &Config, _: &Args) {
    die("text to speech needs x86-64")
}

fn rules_cmd(config: &Config, args: &Args) {
    match args.rest.first().map(String::as_str) {
        Some("check") => {
            let path = args.rest.get(1).map_or_else(|| config.rules.clone(), PathBuf::from);
            let text = match std::fs::read(&path) {
                Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("{}: no rules file", path.display());
                    return;
                }
                Err(e) => die(&format!("{}: {e}", path.display())),
            };
            let (rules, problems) = Rules::parse(&text);
            for p in &problems {
                println!("{}:{}: {}", path.display(), p.line, p.reason);
            }
            println!("{}: {} rules, {} problems", path.display(), rules.list.len(), problems.len());
            if !problems.is_empty() {
                exit(1);
            }
        }
        Some("add") if (3..=5).contains(&args.rest.len()) => {
            let f = |i: usize| args.rest.get(i).map_or("", String::as_str);
            match rules::add(&config.rules, f(1), f(2), f(3), f(4)) {
                Ok(n) => println!("{}:{n}: added", config.rules.display()),
                Err(e) => {
                    eprintln!("speako: {e}");
                    exit(1)
                }
            }
        }
        _ => die("usage: speako rules check [FILE] | speako rules add WORD IPA [WHEN] [NOTE]"),
    }
}

fn paths(config: &Config) {
    let cfg = Config::path();
    match &config.file {
        Some(f) => println!("config\t{}\tread", f.display()),
        None => println!("config\t{}\tnot found, using defaults", cfg.display()),
    }
    #[cfg(target_arch = "x86_64")]
    {
        let missing: Vec<&str> =
            speako::tts::FILES.into_iter().filter(|f| !config.weights_dir.join(f).exists()).collect();
        let state = if missing.is_empty() { "complete".into() } else { format!("missing {}", missing.join(" ")) };
        println!("weights\t{}\t{state}", config.weights_dir.display());
    }
    let rules = match std::fs::read(&config.rules) {
        Ok(b) => {
            let (r, p) = Rules::parse(&String::from_utf8_lossy(&b));
            format!("{} rules, {} problems", r.list.len(), p.len())
        }
        Err(_) => "not found".into(),
    };
    println!("rules\t{}\t{rules}", config.rules.display());
    println!("log\t{}\t{}", config.log.display(), if config.log_enabled { "on" } else { "off" });
}

fn write_wav(path: &str, pcm: &[f32], rate: u32) -> std::io::Result<()> {
    let data = (pcm.len() * 2) as u32;
    let mut o = Vec::with_capacity(44 + pcm.len() * 2);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + data).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&[1, 0, 1, 0]);
    o.extend_from_slice(&rate.to_le_bytes());
    o.extend_from_slice(&(rate * 2).to_le_bytes());
    o.extend_from_slice(&[2, 0, 16, 0]);
    o.extend_from_slice(b"data");
    o.extend_from_slice(&data.to_le_bytes());
    for &x in pcm {
        o.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, o)
}
