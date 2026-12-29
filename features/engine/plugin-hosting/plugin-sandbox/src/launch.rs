//! Starting a child: the program the engine ships (`sandboxed-plugin`), or
//! anything else that speaks [`crate::wire`] (a test's thread).

use std::{
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
};

use plugin_host::Descriptor;

/// A child that has started: its pipes, and the process.
pub struct Launched {
    pub to: Box<dyn Write + Send>,
    pub from: Box<dyn BufRead + Send>,
    pub process: Box<dyn Process>,
}

/// A running child, as the host watches it.
pub trait Process: Send {
    /// Why it ended, once it has: `None` while it runs. Never waits.
    fn ended(&mut self) -> Option<String>;

    /// End it now (it hung). It is reported by [`ended`](Self::ended).
    fn kill(&mut self);

    /// The operating system's id for it, when it's a process.
    fn id(&self) -> Option<u32> {
        None
    }
}

/// Starts a child for one plug-in.
pub trait Launch: Send + Sync {
    /// A child that will host `plugin`.
    ///
    /// # Errors
    ///
    /// The child couldn't be started.
    fn launch(&self, plugin: &Descriptor) -> io::Result<Launched>;
}

/// The child program: `<program> serve`, its stdin and stdout the pipes,
/// its stderr the engine's.
pub struct Program {
    pub program: PathBuf,
    /// The engine renders offline: the child tells its plug-in so.
    pub offline: bool,
}

impl Launch for Program {
    fn launch(&self, _: &Descriptor) -> io::Result<Launched> {
        let mut child = Command::new(&self.program)
            .arg("serve")
            .env("FTS_SANDBOX_PARENT", std::process::id().to_string())
            .args(self.offline.then_some("--offline"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let to = child.stdin.take().ok_or_else(|| io::Error::other("no stdin"))?;
        let from = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
        Ok(Launched {
            to: Box::new(to),
            from: Box::new(BufReader::new(from)),
            process: Box::new(Running(child)),
        })
    }
}

struct Running(Child);

impl Process for Running {
    fn ended(&mut self) -> Option<String> {
        match self.0.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(exit_words(status)),
            Err(why) => Some(why.to_string()),
        }
    }

    fn kill(&mut self) {
        // Already gone is what was wanted.
        let _ = self.0.kill();
    }

    fn id(&self) -> Option<u32> {
        Some(self.0.id())
    }
}

/// How a child ended, as a person reads it.
fn exit_words(status: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("its process was killed by signal {signal}");
        }
    }
    match status.code() {
        Some(0) => "its process ended".into(),
        Some(code) => format!("its process exited with code {code}"),
        None => "its process ended".into(),
    }
}
