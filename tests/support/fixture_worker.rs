#![expect(
    clippy::disallowed_methods,
    reason = "This lifecycle fixture must end with the statuses under test."
)]

use std::{
    fs,
    io::{self, Write},
    time::Duration,
};

struct FaultInput {
    panic: bool,
    stall: Duration,
    cursor: io::Cursor<&'static [u8]>,
    stalled: bool,
}

impl io::Read for FaultInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        assert!(!self.panic, "fixture checker panic");
        if !self.stalled {
            std::thread::sleep(self.stall);
            self.stalled = true;
        }
        io::Read::read(&mut self.cursor, buffer)
    }
}

fn fault_input(mode: &str) -> FaultInput {
    FaultInput {
        panic: mode == "entry-panic",
        stall: Duration::from_millis(if mode == "entry-stall" { 20_000 } else { 2600 }),
        cursor: io::Cursor::new(br#"{"tool_name":"Bash","tool_input":{"command":"true"}}"#),
        stalled: false,
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args
        .next()
        .ok_or_else(|| io::Error::other("missing fixture mode"))?;
    let receipt = args
        .next()
        .ok_or_else(|| io::Error::other("missing fixture receipt path"))?;
    fs::write(&receipt, format!("ready:{}\n", std::process::id()))?;
    match mode.as_str() {
        "entry-stall" | "entry-panic" => {
            let args = ["--runtime".to_owned(), "claude".to_owned()];
            std::process::exit(agent_guard_rust::entry::run(&args, &mut fault_input(&mode)));
        }
        "check-stall" => {
            let home = std::env::var("HOME").map_err(io::Error::other)?;
            let args = ["--runtime", "claude", "--cwd", &home].map(String::from);
            let started = std::time::Instant::now();
            let status = agent_guard_rust::entry::check(
                &args,
                &mut fault_input(&mode),
                &mut io::stdout(),
                &mut io::stderr(),
            );
            fs::write(
                format!("{receipt}.elapsed"),
                started.elapsed().as_micros().to_string(),
            )?;
            std::process::exit(status);
        }
        _ => {}
    }
    io::stdout().write_all(b"fixture worker ready\n")?;
    if mode == "fault" {
        std::process::exit(71);
    }
    loop {
        std::thread::sleep(Duration::from_millis(10));
    }
}
