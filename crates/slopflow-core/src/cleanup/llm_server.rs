//! Loopback `llama-server` supervisor + OpenAI-style HTTP backend (DECISIONS D-11).
//!
//! * Binds ONLY `127.0.0.1`, random free port, random per-run API key passed through the
//!   `LLAMA_API_KEY` environment variable (never argv, which other processes can read).
//! * Speculative-decoding / idle-sleep flag NAMES are data (`spec_args` / `extra_args`), verified
//!   by another package against the real binary — nothing here hard-codes them.
//! * Idle unload = the owner calls [`LlmServer::should_unload`] and drops/stops the server, which
//!   kills the child (guaranteed VRAM release).

use crate::contracts::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LOOPBACK: &str = "127.0.0.1";

#[derive(Debug, thiserror::Error)]
pub enum LlmServerError {
    #[error("failed to spawn llama-server: {0}")]
    Spawn(String),
    #[error("llama-server did not become ready: {0}")]
    NotReady(String),
    #[error("could not allocate a loopback port: {0}")]
    Port(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmServerConfig {
    pub exe: PathBuf,
    pub model: PathBuf,
    pub gpu_layers: i32,
    pub ctx: u32,
    /// Verified-against-the-binary extra flags (e.g. idle sleep, flash-attn).
    pub extra_args: Vec<String>,
    /// 0 = never unload.
    pub idle_unload_s: u32,
    pub speculative: bool,
    /// Draft-model / speculative flags, appended only when `speculative` is true.
    pub spec_args: Vec<String>,
    /// Max time to wait for `/health` to report ready.
    pub start_timeout_ms: u32,
    /// Where the server's stderr goes (startup errors, CUDA/Vulkan messages). None = discarded.
    pub log_file: Option<PathBuf>,
}

impl LlmServerConfig {
    pub fn new(exe: PathBuf, model: PathBuf) -> Self {
        LlmServerConfig {
            exe,
            model,
            gpu_layers: 99,
            ctx: 2048,
            extra_args: vec![],
            idle_unload_s: 600,
            speculative: false,
            spec_args: vec![],
            start_timeout_ms: 30_000,
            log_file: None,
        }
    }

    /// Argument list for a given port (exposed for tests and diagnostics). It never contains
    /// the API key: [`LlmServer::start`] passes that as `LLAMA_API_KEY`.
    pub fn build_args(&self, port: u16) -> Vec<String> {
        let mut a: Vec<String> = vec![
            "--host".into(),
            LOOPBACK.into(),
            "--port".into(),
            port.to_string(),
            "-m".into(),
            self.model.to_string_lossy().into_owned(),
            "-ngl".into(),
            self.gpu_layers.to_string(),
            "-c".into(),
            self.ctx.to_string(),
        ];
        a.extend(self.extra_args.iter().cloned());
        if self.speculative {
            a.extend(self.spec_args.iter().cloned());
        }
        a
    }
}

fn random_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = Sha256::new();
    for _ in 0..4 {
        let mut s = std::collections::hash_map::RandomState::new().build_hasher();
        s.write_u64(std::process::id() as u64);
        h.update(s.finish().to_le_bytes());
    }
    h.update(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            .to_le_bytes(),
    );
    h.update(format!("{:p}", &h as *const _));
    h.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn free_port() -> Result<u16, LlmServerError> {
    let l = std::net::TcpListener::bind((LOOPBACK, 0))
        .map_err(|e| LlmServerError::Port(e.to_string()))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| LlmServerError::Port(e.to_string()))
}

// ---------------------------------------------------------------------------------------------
// HTTP backend
// ---------------------------------------------------------------------------------------------

/// OpenAI-compatible chat-completions client for a loopback server. Only ever talks to
/// `127.0.0.1:<port>`.
#[derive(Debug, Clone)]
pub struct LlmHttpBackend {
    port: u16,
    api_key: String,
}

impl LlmHttpBackend {
    pub fn new(port: u16, api_key: impl Into<String>) -> Self {
        LlmHttpBackend {
            port,
            api_key: api_key.into(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{LOOPBACK}:{}{path}", self.port)
    }

    pub fn health(&self, timeout: Duration) -> bool {
        ureq::get(&self.url("/health"))
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .timeout(timeout)
            .call()
            .map(|r| r.status() == 200)
            .unwrap_or(false)
    }
}

fn map_ureq_err(e: ureq::Error) -> LlmError {
    match e {
        ureq::Error::Status(code, resp) => {
            let mut body = String::new();
            let _ = resp.into_reader().take(300).read_to_string(&mut body);
            LlmError::Backend(format!("http {code}: {body}"))
        }
        ureq::Error::Transport(t) => {
            // Walk the source chain for an io::Error first (most reliable), then fall back to
            // message heuristics (Windows: 10060 = timed out, 10061 = refused).
            let mut kind = None;
            let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&t);
            while let Some(e) = src {
                if let Some(io) = e.downcast_ref::<std::io::Error>() {
                    kind = Some(io.kind());
                    break;
                }
                src = e.source();
            }
            let s = t.to_string().to_lowercase();
            if matches!(
                kind,
                Some(std::io::ErrorKind::TimedOut) | Some(std::io::ErrorKind::WouldBlock)
            ) || s.contains("timed out")
                || s.contains("timeout")
                || s.contains("10060")
                || s.contains("failed to respond")
            {
                LlmError::Timeout
            } else if matches!(kind, Some(std::io::ErrorKind::ConnectionRefused))
                || s.contains("refused")
                || s.contains("10061")
            {
                LlmError::NotRunning
            } else {
                LlmError::Backend(t.to_string())
            }
        }
    }
}

impl LlmBackend for LlmHttpBackend {
    fn complete(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let mut messages = vec![serde_json::json!({"role": "system", "content": req.system})];
        for (u, a) in &req.turns {
            messages.push(serde_json::json!({"role": "user", "content": u}));
            messages.push(serde_json::json!({"role": "assistant", "content": a}));
        }
        messages.push(serde_json::json!({"role": "user", "content": req.user}));
        let body = serde_json::json!({
            "model": "slopflow-cleanup",
            "messages": messages,
            "max_tokens": req.max_tokens,
            "temperature": req.temperature,
            "stream": false,
            "cache_prompt": true,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        let t0 = Instant::now();
        let resp = ureq::post(&self.url("/v1/chat/completions"))
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .timeout(Duration::from_millis(req.timeout_ms.max(1) as u64))
            .send_json(body)
            .map_err(map_ureq_err)?;
        let v: serde_json::Value = resp
            .into_json()
            .map_err(|e| LlmError::Backend(format!("bad json: {e}")))?;
        let text = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| LlmError::Backend("missing choices[0].message.content".into()))?
            .to_string();
        Ok(LlmResponse {
            text,
            prompt_tokens: v["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32,
            completion_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0) as u32,
            elapsed_ms: t0.elapsed().as_millis().min(u32::MAX as u128) as u32,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Supervisor
// ---------------------------------------------------------------------------------------------

pub struct LlmServer {
    child: Mutex<Option<Child>>,
    backend: LlmHttpBackend,
    idle_unload_s: u32,
    epoch: Instant,
    last_used_ms: AtomicU64,
}

impl LlmServer {
    /// Spawn `llama-server` and wait until `/health` is ready (or the child dies / times out).
    pub fn start(cfg: &LlmServerConfig) -> Result<Self, LlmServerError> {
        Self::start_with(cfg, |_| {})
    }

    /// Like [`LlmServer::start`], calling `on_spawn(pid)` right after the child exists and
    /// before the (possibly long) model load, e.g. to tie the child's lifetime to ours.
    pub fn start_with(
        cfg: &LlmServerConfig,
        on_spawn: impl FnOnce(u32),
    ) -> Result<Self, LlmServerError> {
        let port = free_port()?;
        let key = random_key();
        let stderr = cfg
            .log_file
            .as_ref()
            .and_then(|p| std::fs::File::create(p).ok())
            .map(Stdio::from)
            .unwrap_or_else(Stdio::null);
        let mut cmd = Command::new(&cfg.exe);
        cmd.args(cfg.build_args(port))
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr);
        if let Some(dir) = cfg.exe.parent() {
            // The CUDA/Vulkan DLLs sit next to llama-server.exe.
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = cmd
            .spawn()
            .map_err(|e| LlmServerError::Spawn(format!("{}: {e}", cfg.exe.display())))?;
        on_spawn(child.id());
        let server = LlmServer {
            child: Mutex::new(Some(child)),
            backend: LlmHttpBackend::new(port, key),
            idle_unload_s: cfg.idle_unload_s,
            epoch: Instant::now(),
            last_used_ms: AtomicU64::new(0),
        };
        let deadline = Instant::now() + Duration::from_millis(cfg.start_timeout_ms as u64);
        loop {
            if !server.is_running() {
                return Err(LlmServerError::NotReady(
                    "process exited during startup".into(),
                ));
            }
            if server.backend.health(Duration::from_millis(500)) {
                server.mark_used(server.now_ms());
                return Ok(server);
            }
            if Instant::now() >= deadline {
                return Err(LlmServerError::NotReady(format!(
                    "no healthy response within {} ms",
                    cfg.start_timeout_ms
                )));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn port(&self) -> u16 {
        self.backend.port
    }

    /// OS process id of the running child (for tying its lifetime to ours).
    pub fn pid(&self) -> Option<u32> {
        let g = self.child.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref().map(|c| c.id())
    }

    /// Milliseconds since this server object was created (the clock used by `should_unload`).
    pub fn now_ms(&self) -> Millis {
        self.epoch.elapsed().as_millis() as Millis
    }

    pub fn mark_used(&self, now: Millis) {
        self.last_used_ms.store(now, Ordering::Relaxed);
    }

    pub fn last_used_ms(&self) -> Millis {
        self.last_used_ms.load(Ordering::Relaxed)
    }

    /// True when idle unload is enabled and the server has been idle long enough.
    pub fn should_unload(&self, now: Millis) -> bool {
        self.idle_unload_s > 0
            && now.saturating_sub(self.last_used_ms()) >= self.idle_unload_s as u64 * 1000
    }

    /// Child process still alive?
    pub fn is_running(&self) -> bool {
        let mut g = self.child.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Kill the child and release its VRAM. Idempotent.
    pub fn stop(&self) {
        let mut g = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut c) = g.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Start (or restart after a crash/unload) so that `slot` holds a running server.
    /// Returns `Ok(true)` if a (re)start happened.
    pub fn ensure_running(
        slot: &mut Option<LlmServer>,
        cfg: &LlmServerConfig,
    ) -> Result<bool, LlmServerError> {
        if slot.as_ref().map(|s| s.is_running()).unwrap_or(false) {
            return Ok(false);
        }
        if let Some(old) = slot.take() {
            old.stop();
        }
        *slot = Some(LlmServer::start(cfg)?);
        Ok(true)
    }
}

impl LlmBackend for LlmServer {
    fn complete(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        if !self.is_running() {
            return Err(LlmError::NotRunning);
        }
        self.mark_used(self.now_ms());
        let r = self.backend.complete(req);
        self.mark_used(self.now_ms());
        r
    }
}

impl Drop for LlmServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// One-shot fake server on 127.0.0.1; returns (port, join handle yielding the raw request).
    fn fake(status: &str, body: String, delay_ms: u64) -> (u16, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let status = status.to_string();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = s.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(idx) = text.find("\r\n\r\n") {
                    let len = text[..idx]
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= idx + 4 + len {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(delay_ms));
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
            String::from_utf8_lossy(&buf).to_string()
        });
        (port, h)
    }

    fn req() -> LlmRequest {
        LlmRequest {
            system: "sys".into(),
            turns: vec![("a".into(), "b".into())],
            user: "hello".into(),
            max_tokens: 64,
            temperature: 0.0,
            timeout_ms: 2000,
        }
    }

    #[test]
    fn http_backend_posts_openai_chat_and_parses_reply() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"Hello."}}],"usage":{"prompt_tokens":12,"completion_tokens":3}}"#;
        let (port, h) = fake("200 OK", body.into(), 0);
        let b = LlmHttpBackend::new(port, "secret");
        let r = b.complete(&req()).unwrap();
        assert_eq!(r.text, "Hello.");
        assert_eq!((r.prompt_tokens, r.completion_tokens), (12, 3));
        let raw = h.join().unwrap();
        assert!(raw.starts_with("POST /v1/chat/completions"));
        assert!(raw.to_lowercase().contains("authorization: bearer secret"));
        let body: serde_json::Value =
            serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["temperature"], 0.0);
        assert_eq!(body["max_tokens"], 64);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "a");
        assert_eq!(body["messages"][2]["role"], "assistant");
        assert_eq!(body["messages"][3]["content"], "hello");
    }

    #[test]
    fn http_backend_maps_server_error() {
        let (port, _h) = fake("500 Internal Server Error", "{\"error\":\"oom\"}".into(), 0);
        let e = LlmHttpBackend::new(port, "k").complete(&req()).unwrap_err();
        assert!(matches!(e, LlmError::Backend(m) if m.contains("500")));
    }

    #[test]
    fn http_backend_times_out() {
        let (port, _h) = fake("200 OK", "{}".into(), 1500);
        let mut r = req();
        r.timeout_ms = 150;
        let e = LlmHttpBackend::new(port, "k").complete(&r).unwrap_err();
        assert_eq!(e, LlmError::Timeout);
    }

    #[test]
    fn http_backend_not_running_when_nothing_listens() {
        let port = free_port().unwrap();
        let e = LlmHttpBackend::new(port, "k").complete(&req()).unwrap_err();
        assert!(matches!(e, LlmError::NotRunning | LlmError::Backend(_)));
    }

    #[test]
    fn http_backend_bad_body() {
        let (port, _h) = fake("200 OK", "{\"nope\":1}".into(), 0);
        let e = LlmHttpBackend::new(port, "k").complete(&req()).unwrap_err();
        assert!(matches!(e, LlmError::Backend(_)));
    }

    #[test]
    fn args_bind_loopback_only_and_respect_speculative_flag() {
        let mut cfg = LlmServerConfig::new("llama-server.exe".into(), "m.gguf".into());
        cfg.extra_args = vec!["--extra".into()];
        cfg.spec_args = vec!["--draft".into(), "d.gguf".into()];
        let a = cfg.build_args(1234);
        let i = a.iter().position(|x| x == "--host").unwrap();
        assert_eq!(a[i + 1], "127.0.0.1");
        assert!(!a.contains(&"--api-key".to_string()));
        assert!(a.contains(&"--extra".to_string()));
        assert!(!a.contains(&"--draft".to_string()));
        cfg.speculative = true;
        assert!(cfg.build_args(1234).contains(&"--draft".to_string()));
    }

    #[test]
    fn random_keys_differ_and_ports_are_loopback_free() {
        assert_ne!(random_key(), random_key());
        assert_eq!(random_key().len(), 32);
        assert!(free_port().unwrap() > 0);
    }

    #[test]
    fn start_fails_cleanly_for_missing_exe() {
        let cfg = LlmServerConfig::new("definitely-not-a-real-llama-server.exe".into(), "m".into());
        assert!(matches!(
            LlmServer::start(&cfg),
            Err(LlmServerError::Spawn(_))
        ));
    }

    #[test]
    fn idle_unload_logic() {
        let s = LlmServer {
            child: Mutex::new(None),
            backend: LlmHttpBackend::new(1, "k"),
            idle_unload_s: 10,
            epoch: Instant::now(),
            last_used_ms: AtomicU64::new(0),
        };
        s.mark_used(1_000);
        assert!(!s.should_unload(10_999));
        assert!(s.should_unload(11_000));
        assert!(!s.is_running());
        assert_eq!(s.complete(&req()).unwrap_err(), LlmError::NotRunning);
        let never = LlmServer {
            child: Mutex::new(None),
            backend: LlmHttpBackend::new(1, "k"),
            idle_unload_s: 0,
            epoch: Instant::now(),
            last_used_ms: AtomicU64::new(0),
        };
        assert!(!never.should_unload(u64::MAX));
    }

    #[test]
    fn ensure_running_reports_start_error() {
        let cfg = LlmServerConfig::new("nope-nope.exe".into(), "m".into());
        let mut slot = None;
        assert!(LlmServer::ensure_running(&mut slot, &cfg).is_err());
        assert!(slot.is_none());
    }
}
