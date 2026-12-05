//! Spec-compliant `greetd` IPC client using 4-byte native-endian length framing
//! and JSON payloads over `$GREETD_SOCK`.

use serde::{Deserialize, Serialize};
use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

const MAX_IPC_FRAME_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GreetdRequest {
    CreateSession { username: String },
    PostAuthMessageResponse { response: Option<String> },
    StartSession { cmd: Vec<String>, env: Vec<String> },
    CancelSession,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GreetdResponse {
    Success,
    Error {
        error_type: GreetdErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: AuthMessageType,
        auth_message: String,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GreetdErrorType {
    AuthError,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}

pub fn write_message<W: Write>(writer: &mut W, req: &GreetdRequest) -> Result<(), String> {
    let payload = serde_json::to_vec(req).map_err(|e| format!("JSON serialize error: {e}"))?;
    let len = u32::try_from(payload.len()).map_err(|_| "IPC payload too large".to_string())?;
    writer
        .write_all(&len.to_ne_bytes())
        .map_err(|e| format!("IPC write length error: {e}"))?;
    writer
        .write_all(&payload)
        .map_err(|e| format!("IPC write payload error: {e}"))?;
    writer.flush().map_err(|e| format!("IPC flush error: {e}"))
}

pub fn read_message<R: Read>(reader: &mut R) -> Result<GreetdResponse, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| format!("IPC read length error: {e}"))?;
    let len = u32::from_ne_bytes(len_buf) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(format!("invalid greetd IPC frame size: {len}"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("IPC read payload error: {e}"))?;
    serde_json::from_slice(&buf).map_err(|e| format!("JSON deserialize error: {e}"))
}

/// Connects to `$GREETD_SOCK`, authenticates `username` with `password`, and starts
/// `session_cmd`. Returns a clear message when launched outside `greetd` previewing.
pub fn authenticate_and_start(
    username: &str,
    password: &str,
    session_cmd: &str,
) -> Result<(), String> {
    let Ok(sock_path) = env::var("GREETD_SOCK") else {
        return Err("Preview mode: GREETD_SOCK is not set".to_string());
    };
    let mut stream = UnixStream::connect(&sock_path)
        .map_err(|e| format!("failed to connect to GREETD_SOCK '{sock_path}': {e}"))?;

    authenticate_over_stream(&mut stream, username, password, session_cmd)
}

pub(crate) fn authenticate_over_stream<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
    session_cmd: &str,
) -> Result<(), String> {
    write_message(
        stream,
        &GreetdRequest::CreateSession {
            username: username.to_string(),
        },
    )?;

    let mut sent_password = false;
    loop {
        match read_message(stream)? {
            GreetdResponse::Success => break,
            GreetdResponse::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                let response = match auth_message_type {
                    AuthMessageType::Secret | AuthMessageType::Visible => {
                        if sent_password {
                            let _ = write_message(stream, &GreetdRequest::CancelSession);
                            return Err("Authentication requires additional input".to_string());
                        }
                        sent_password = true;
                        Some(password.to_string())
                    }
                    AuthMessageType::Info | AuthMessageType::Error => None,
                };
                if auth_message_type == AuthMessageType::Error {
                    log::warn!("greetd auth notice: {auth_message}");
                }
                write_message(stream, &GreetdRequest::PostAuthMessageResponse { response })?;
            }
            GreetdResponse::Error {
                error_type,
                description,
            } => {
                let _ = write_message(stream, &GreetdRequest::CancelSession);
                return Err(match error_type {
                    GreetdErrorType::AuthError => "Incorrect password".to_string(),
                    GreetdErrorType::Error => description,
                });
            }
        }
    }

    let cmd_vec: Vec<String> = session_cmd
        .split_whitespace()
        .map(ToString::to_string)
        .collect();
    write_message(
        stream,
        &GreetdRequest::StartSession {
            cmd: cmd_vec,
            env: vec![
                "XDG_CURRENT_DESKTOP=Eon".to_string(),
                "XDG_SESSION_TYPE=wayland".to_string(),
            ],
        },
    )?;

    match read_message(stream)? {
        GreetdResponse::Success => Ok(()),
        GreetdResponse::Error { description, .. } => Err(description),
        other => Err(format!("unexpected start_session response: {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::os::unix::net::UnixStream;
    use std::thread;

    #[test]
    fn frames_requests_and_responses_with_native_endian_length() {
        let mut buf = Vec::new();
        let req = GreetdRequest::CreateSession {
            username: "andrii".into(),
        };
        write_message(&mut buf, &req).unwrap();
        let len = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
        assert_eq!(len + 4, buf.len());

        let resp_json = br#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"}"#;
        let mut resp_frame = (resp_json.len() as u32).to_ne_bytes().to_vec();
        resp_frame.extend_from_slice(resp_json);
        let mut cursor = Cursor::new(resp_frame);
        let parsed = read_message(&mut cursor).unwrap();
        assert_eq!(
            parsed,
            GreetdResponse::AuthMessage {
                auth_message_type: AuthMessageType::Secret,
                auth_message: "Password:".into(),
            }
        );
    }

    #[test]
    fn mock_unix_socket_auth_handshake_succeeds() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let handle = thread::spawn(move || {
            // 1. CreateSession
            let mut hdr = [0u8; 4];
            server.read_exact(&mut hdr).unwrap();
            let mut body = vec![0u8; u32::from_ne_bytes(hdr) as usize];
            server.read_exact(&mut body).unwrap();
            let req1: GreetdRequest = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                req1,
                GreetdRequest::CreateSession {
                    username: "andrii".into()
                }
            );

            // Ask for password
            let r1 = serde_json::to_vec(&GreetdResponse::AuthMessage {
                auth_message_type: AuthMessageType::Secret,
                auth_message: "Password:".into(),
            })
            .unwrap();
            server.write_all(&(r1.len() as u32).to_ne_bytes()).unwrap();
            server.write_all(&r1).unwrap();

            // 2. Receive password
            server.read_exact(&mut hdr).unwrap();
            let mut body2 = vec![0u8; u32::from_ne_bytes(hdr) as usize];
            server.read_exact(&mut body2).unwrap();
            let req2: GreetdRequest = serde_json::from_slice(&body2).unwrap();
            assert_eq!(
                req2,
                GreetdRequest::PostAuthMessageResponse {
                    response: Some("secret123".into())
                }
            );

            let ok = serde_json::to_vec(&GreetdResponse::Success).unwrap();
            server.write_all(&(ok.len() as u32).to_ne_bytes()).unwrap();
            server.write_all(&ok).unwrap();

            // 3. Receive StartSession
            server.read_exact(&mut hdr).unwrap();
            let mut body3 = vec![0u8; u32::from_ne_bytes(hdr) as usize];
            server.read_exact(&mut body3).unwrap();
            let req3: GreetdRequest = serde_json::from_slice(&body3).unwrap();
            assert!(matches!(req3, GreetdRequest::StartSession { .. }));

            server.write_all(&(ok.len() as u32).to_ne_bytes()).unwrap();
            server.write_all(&ok).unwrap();
        });

        authenticate_over_stream(&mut client, "andrii", "secret123", "eon-session").unwrap();
        handle.join().unwrap();
    }
}
