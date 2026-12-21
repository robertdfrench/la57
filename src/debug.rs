//! The study process owns this read-only Unix socket while holding the course lock.
//! Send "state\n" or "events\n". Replies are newline-delimited JSON.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::Duration,
};

const HISTORY: usize = 64;

#[derive(Clone, Copy, clap::Subcommand)]
pub enum Command {
    /// Print the current card, scheduler state, background jobs and correction prerequisites
    State,
    /// Replay the last 64 session events and follow new events as JSON lines
    Events,
}

fn socket_path() -> Result<PathBuf> {
    Ok(crate::review::state_path()?
        .with_file_name("debug")
        .join("session.sock"))
}

pub fn client(command: Command) -> Result<()> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(&path).with_context(|| {
        format!(
            "Could not connect to {}. Start the updated srmeeseeks study session.",
            path.display()
        )
    })?;
    let request = match command {
        Command::State => "state\n",
        Command::Events => "events\n",
    };
    stream.write_all(request.as_bytes())?;
    let mut output = io::stdout().lock();
    match command {
        Command::State => {
            let state: Value = serde_json::from_reader(stream)?;
            serde_json::to_writer_pretty(&mut output, &state)?;
            writeln!(output)?;
        }
        Command::Events => {
            io::copy(&mut BufReader::new(stream), &mut output)?;
        }
    }
    Ok(())
}

type Line = Arc<Vec<u8>>;
struct Request {
    command: Command,
    reply: SyncSender<Line>,
}

fn line(value: &Value) -> Line {
    let mut bytes = serde_json::to_vec(value).expect("serialize JSON");
    bytes.push(b'\n');
    Arc::new(bytes)
}

fn serve(mut stream: UnixStream, requests: mpsc::Sender<Request>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut command = String::new();
    BufReader::new((&stream).take(32)).read_line(&mut command)?;
    let command = match command.as_str() {
        "state\n" => Command::State,
        "events\n" => Command::Events,
        _ => return stream.write_all(b"{\"error\":\"expected state or events\"}\n"),
    };
    let (reply, messages) = mpsc::sync_channel(HISTORY + 16);
    if requests.send(Request { command, reply }).is_err() {
        return Ok(());
    }
    loop {
        match messages.recv_timeout(Duration::from_secs(30)) {
            Ok(bytes) => stream.write_all(&bytes)?,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) if matches!(command, Command::Events) => {
                stream.write_all(b"{\"event\":\"heartbeat\"}\n")?;
            }
            Err(_) => return Ok(()),
        }
    }
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
    requests: Receiver<Request>,
    send: mpsc::Sender<Request>,
    clients: Arc<()>,
    subscribers: Vec<SyncSender<Line>>,
    history: VecDeque<Line>,
    previous: Value,
    sequence: u64,
}

impl Server {
    pub fn open() -> Result<Self> {
        Self::bind(&socket_path()?)
    }

    fn bind(path: &Path) -> Result<Self> {
        let directory = path.parent().unwrap();
        match fs::DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        let meta = directory.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.permissions().mode() & 0o077 == 0,
            "Debug directory must be private: {}",
            directory.display()
        );
        // The course lock excludes another session. Only remove a stale socket.
        match path.symlink_metadata() {
            Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path)?,
            Ok(_) => anyhow::bail!("Debug socket path is occupied: {}", path.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let listener =
            UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let (send, requests) = mpsc::channel();
        Ok(Self {
            listener,
            path: path.into(),
            send,
            requests,
            clients: Arc::new(()),
            subscribers: vec![],
            history: VecDeque::new(),
            previous: Value::Null,
            sequence: 0,
        })
    }

    pub fn poll(
        &mut self,
        state: Value,
        action: Option<&str>,
        detail: impl Fn() -> Value,
    ) -> Result<()> {
        if action == Some("course_restarted") {
            self.history.clear();
            self.previous = Value::Null;
        }
        if self.previous != state || action.is_some() {
            self.sequence += 1;
            let event = action.unwrap_or_else(|| {
                if self.previous.is_null() {
                    "session_started"
                } else if self.previous["screen"] != state["screen"] {
                    "screen_changed"
                } else if self.previous["card"]["id"] != state["card"]["id"] {
                    "card_selected"
                } else {
                    "state_changed"
                }
            });
            let bytes = line(&json!({"seq":self.sequence,"time":crate::review::now(),
                "event":event,"remaining_before":self.previous["corrections_remaining"],"state":state}));
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(bytes.clone());
            self.subscribers
                .retain(|client| client.try_send(bytes.clone()).is_ok());
            self.previous = state;
        }
        for _ in 0..16 {
            match self.listener.accept() {
                Ok((stream, _)) if Arc::strong_count(&self.clients) <= 16 => {
                    let token = self.clients.clone();
                    let send = self.send.clone();
                    thread::Builder::new()
                        .name("study-debug".into())
                        .spawn(move || {
                            let _client = token;
                            let _ = serve(stream, send);
                        })?;
                }
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e.into()),
            }
        }
        for request in self.requests.try_iter() {
            match request.command {
                Command::State => {
                    let mut state = self.previous.clone();
                    state["seq"] = self.sequence.into();
                    state["pending_corrections"] = detail();
                    let _ = request.reply.try_send(line(&state));
                }
                Command::Events => {
                    for bytes in &self.history {
                        let _ = request.reply.try_send(bytes.clone());
                    }
                    self.subscribers.push(request.reply);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
