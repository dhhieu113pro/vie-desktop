use std::{fs::File, io::ErrorKind, path::Path, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, ensure};
use axum::{body, http::HeaderMap};
use ezrouter::{AppState, Config, Database, HttpUpstreamProvider, auth::AuthenticatedUser};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub address: String,
    pub model: String,
    pub requires_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_key: Option<String>,
    #[serde(skip)]
    pub session_key: String,
}

impl Profile {
    pub fn new(name: &str, address: &str, model: &str, key: &str) -> Result<Self> {
        ensure!(!name.trim().is_empty(), "Enter a provider name.");
        ensure!(!model.trim().is_empty(), "Enter a model ID.");
        let endpoint =
            Url::parse(address.trim()).context("Enter an OpenAI-compatible base URL.")?;
        let local = matches!(
            endpoint.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        );
        ensure!(
            (endpoint.scheme() == "https" || (endpoint.scheme() == "http" && local))
                && endpoint.host_str().is_some()
                && endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "Use an HTTPS provider base URL or a local HTTP URL."
        );
        let base = endpoint.as_str().trim_end_matches('/');
        Ok(Self {
            name: name.trim().to_owned(),
            address: base
                .strip_suffix("/chat/completions")
                .unwrap_or(base)
                .to_owned(),
            model: model.trim().to_owned(),
            requires_key: !key.trim().is_empty(),
            protected_key: None,
            session_key: key.trim().to_owned(),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profiles {
    pub items: Vec<Profile>,
    pub selected: Option<usize>,
    #[serde(default)]
    pub fallback: bool,
}

impl Profiles {
    pub fn read(root: &Path) -> Result<Self> {
        match File::open(root.join("ai-providers.json")) {
            Ok(file) => {
                let profiles: Self = serde_json::from_reader(file)?;
                #[cfg(windows)]
                let profiles = {
                    let mut profiles = profiles;
                    for item in &mut profiles.items {
                        if let Some(saved) = &item.protected_key {
                            item.requires_key = true;
                            item.session_key =
                                credentials::restore(saved, &item.address).unwrap_or_default();
                        }
                    }
                    profiles
                };
                Ok(profiles)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        #[cfg(windows)]
        let stored = {
            let mut stored = self.clone();
            for item in &mut stored.items {
                if !item.session_key.is_empty() {
                    item.protected_key = Some(credentials::protect(&item.session_key, &item.address)
                        .context("Windows could not encrypt the API key. Provider settings were not saved.")?);
                }
            }
            stored
        };
        #[cfg(not(windows))]
        let stored = self;
        serde_json::to_writer(&mut file, &stored)?;
        file.persist(root.join("ai-providers.json"))?;
        Ok(())
    }

    pub fn selected(&self) -> Option<&Profile> {
        self.items.get(self.selected?)
    }

    pub fn has_selection(&self) -> bool {
        if self.fallback {
            !self.items.is_empty()
        } else {
            self.selected().is_some()
        }
    }

    pub fn route(&self) -> Result<Route> {
        if !self.fallback {
            return self.direct_route(self.selected.context("Choose an AI provider first.")?);
        }
        let candidates: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, profile)| !profile.requires_key || !profile.session_key.is_empty())
            .map(|(index, _)| index)
            .collect();
        ensure!(
            !candidates.is_empty(),
            "Default fallback needs a provider with its API key available."
        );
        Ok(Route {
            profiles: self.items.clone(),
            selection: Selection::Fallback(candidates),
        })
    }

    pub fn direct_route(&self, index: usize) -> Result<Route> {
        let current = self
            .items
            .get(index)
            .context("Choose an AI provider first.")?;
        ensure!(
            !current.requires_key || !current.session_key.is_empty(),
            "Enter the selected provider's API key in Manage AI providers."
        );
        Ok(Route {
            profiles: self.items.clone(),
            selection: Selection::Direct(index),
        })
    }
}

#[cfg(windows)]
mod credentials {
    use anyhow::{Result, ensure};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    pub fn protect(key: &str, address: &str) -> Result<String> {
        Ok(STANDARD.encode(transform(key.as_bytes(), address, true)?))
    }

    pub fn restore(saved: &str, address: &str) -> Result<String> {
        Ok(String::from_utf8(transform(
            &STANDARD.decode(saved)?,
            address,
            false,
        )?)?)
    }

    fn transform(bytes: &[u8], address: &str, encrypt: bool) -> Result<Vec<u8>> {
        fn blob(value: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
            Ok(CRYPT_INTEGER_BLOB {
                cbData: value.len().try_into()?,
                pbData: value.as_ptr().cast_mut(),
            })
        }
        ensure!(!bytes.is_empty(), "Empty credential");
        let input = blob(bytes)?;
        // Bind the key to its endpoint so editing the JSON cannot redirect credentials.
        let context = format!("Vie Voices provider v1/{address}");
        let entropy = blob(context.as_bytes())?;
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: DPAPI reads the live input buffers synchronously. Its successful
        // output belongs to LocalFree. Use current-user scope and never open prompts.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    &entropy,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    &entropy,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            ensure!(!output.pbData.is_null(), "Missing DPAPI output");
            let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Ok(data)
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_provider_keys_survive_restart_and_reject_redirects() -> Result<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("ai-providers.json");
    let mut profiles = Profiles::default();
    profiles
        .items
        .push(Profile::new("A", "https://a.test", "model", "dummy-key")?);
    profiles
        .items
        .push(Profile::new("B", "https://b.test", "model", "another-key")?);
    profiles.save(root.path())?;
    let saved = std::fs::read_to_string(&file)?;
    assert!(!saved.contains("dummy-key") && !saved.contains("another-key"));
    std::fs::write(
        &file,
        saved.replace("https://a.test", "https://redirect.test"),
    )?;
    let loaded = Profiles::read(root.path())?;
    assert!(loaded.direct_route(0).is_err());
    assert!(loaded.items[1].session_key == "another-key");
    loaded.save(root.path())?;
    std::fs::write(
        &file,
        std::fs::read_to_string(&file)?.replace("https://redirect.test", "https://a.test"),
    )?;
    assert!(Profiles::read(root.path())?.items[0].session_key == "dummy-key");
    Ok(())
}

enum Selection {
    Direct(usize),
    Fallback(Vec<usize>),
}

pub struct Route {
    profiles: Vec<Profile>,
    selection: Selection,
}

pub struct ChatRouter {
    runtime: tokio::runtime::Runtime,
    state: AppState,
    model: String,
    session_keys: Vec<String>,
    timeout: Duration,
}

impl Route {
    pub fn test_connection(self) -> Result<()> {
        let reply = self.open()?.request(
            "Reply briefly with OK.",
            "Connection test from Vie Voices.".into(),
            Duration::from_secs(30),
        )?;
        ensure!(
            !reply.trim().is_empty(),
            "The model returned an empty reply."
        );
        Ok(())
    }

    pub fn open(self) -> Result<ChatRouter> {
        // Keep upstream credentials and the router's request logs in memory.
        // The router is called directly and has no network listener of its own.
        let db = Arc::new(Database::open_in_memory(None)?);
        for (index, profile) in self.profiles.iter().enumerate() {
            db.create_provider(
                &profile.name,
                &format!("vie-{index}"),
                "openai",
                &profile.address,
                &profile.session_key,
                &json!([profile.model]),
                !profile.requires_key || !profile.session_key.is_empty(),
            )?;
        }
        let mut config = Config::parse(None, None, None, None).map_err(anyhow::Error::msg)?;
        let (model, candidates, timeout) = match self.selection {
            Selection::Direct(index) => (
                format!("vie-{index}/{}", self.profiles[index].model),
                vec![index],
                Duration::from_secs(120),
            ),
            Selection::Fallback(candidates) => {
                let models: Vec<_> = candidates
                    .iter()
                    .map(|&index| format!("vie-{index}/{}", self.profiles[index].model))
                    .collect();
                let name = "vie-default-fallback";
                db.create_combo(name, &json!(models), "fallback")?;
                config.upstream_request_timeout_secs = 60;
                let timeout = Duration::from_secs(60 * candidates.len() as u64 + 5);
                (name.to_owned(), candidates, timeout)
            }
        };
        let upstream = HttpUpstreamProvider::new(None, None, None, 10, 30, 45);
        let state = AppState::with_provider_and_db(config, Arc::new(upstream), db);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut session_keys: Vec<_> = candidates
            .into_iter()
            .map(|index| &self.profiles[index].session_key)
            .filter(|key| !key.is_empty())
            .cloned()
            .collect();
        session_keys.sort_by_key(|key| std::cmp::Reverse(key.len()));
        Ok(ChatRouter {
            runtime,
            state,
            model,
            session_keys,
            timeout,
        })
    }
}

impl ChatRouter {
    pub fn complete(&self, system: &str, content: String) -> Result<String> {
        self.request(system, content.into(), self.timeout)
    }

    pub fn with_frames(
        &self,
        system: &str,
        content: String,
        frames: Vec<(u64, String)>,
    ) -> Result<String> {
        let mut parts = vec![json!({"type":"text","text":content})];
        for (ms, data) in frames {
            parts.push(json!({"type":"text","text":format!("Frame at {ms} ms")}));
            parts.push(json!({"type":"image_url","image_url":{"url":format!("data:image/jpeg;base64,{data}")}}));
        }
        self.request(system, parts.into(), self.timeout)
    }
    fn request(
        &self,
        system: &str,
        content: serde_json::Value,
        timeout: Duration,
    ) -> Result<String> {
        let payload = serde_json::from_value(json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": content}
            ],
            "stream": false
        }))?;
        let auth = AuthenticatedUser {
            key_id: "vie-desktop".into(),
            key: self.state.config.api_key.clone(),
            name: "Vie Voices".into(),
            role: "user".into(),
        };
        self.runtime.block_on(async {
            let response = tokio::time::timeout(
                timeout,
                ezrouter::routes::chat::execute_chat_completions(
                    auth,
                    self.state.clone(),
                    HeaderMap::new(),
                    payload,
                ),
            )
            .await
            .context("Timed out waiting for the provider.")?
            .map_err(|error| {
                let mut message = error.to_string();
                for key in &self.session_keys {
                    message = message.replace(key, "[redacted]");
                }
                anyhow::anyhow!("ezRouter: {message}")
            })?;
            let status = response.status();
            ensure!(status.is_success(), "ezRouter returned HTTP {status}.");
            let bytes = body::to_bytes(response.into_body(), 2 * 1024 * 1024).await?;
            let json: serde_json::Value = serde_json::from_slice(&bytes)?;
            Ok(json
                .pointer("/choices/0/message/content")
                .and_then(|value| value.as_str())
                .context("The routed model returned no text")?
                .to_owned())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, routing::post};
    use serde_json::Value;
    use tokio::sync::oneshot;

    #[test]
    fn routes_dubbing_translation_and_review_and_protects_keys() -> Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))?;
        let address = listener.local_addr()?;
        let (sent, received) = std::sync::mpsc::channel();
        let upstream = Router::new()
            .route(
                "/v1/chat/completions",
                post(
                    |State(sent): State<std::sync::mpsc::Sender<(HeaderMap, Value)>>,
                     headers: HeaderMap,
                     Json(payload): Json<Value>| async move {
                        use axum::http::StatusCode;
                        if headers["authorization"] != "Bearer test-secret" {
                            return (StatusCode::UNAUTHORIZED, Json(json!({
                                "error": {"message": "Rejected wrong-key"}
                            })));
                        }
                        let body=&payload["messages"][1]["content"];
                        let content = body.as_str().or_else(||body[0]["text"].as_str()).unwrap();
                        let answer = if content.contains(r#""draft""#) {
                            "Xin chào!"
                        } else if content == "Connection test from Vie Voices." {
                            "OK"
                        } else {
                            "Tạm biệt"
                        };
                        sent.send((headers, payload)).unwrap();
                        (StatusCode::OK, Json(json!({
                            "id": "test", "object": "chat.completion", "created": 1,
                            "model": "vendor/model",
                            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
                            "choices": [{"index": 0,
                                "message": {"role": "assistant", "content": json!([answer]).to_string()},
                                "finish_reason": "stop"}],
                        })))
                    },
                ),
            )
            .route(
                "/primary/v1/chat/completions",
                post(|State(sent): State<std::sync::mpsc::Sender<(HeaderMap, Value)>>,
                      headers: HeaderMap, Json(payload): Json<Value>| async move {
                    sent.send((headers, payload)).unwrap();
                    (
                        axum::http::StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({"error":{"message":"Primary unavailable"}})),
                    )
                }),
            )
            .with_state(sent);
        let (stop, stopped) = oneshot::channel();
        let server = std::thread::spawn(move || {
            runtime.block_on(async {
                axum::serve(listener, upstream)
                    .with_graceful_shutdown(async {
                        let _ = stopped.await;
                    })
                    .await
            })
        });

        let profiles = Profiles {
            items: vec![
                Profile::new(
                    "Primary",
                    &format!("http://{address}/primary/v1"),
                    "primary-model",
                    "primary-secret",
                )?,
                Profile::new(
                    "Selected",
                    &format!("http://{address}/v1/chat/completions"),
                    "vendor/model",
                    "test-secret",
                )?,
            ],
            selected: Some(1),
            fallback: false,
        };
        profiles.route()?.test_connection()?;
        let mut rejected = profiles.clone();
        rejected.items[1].session_key = "wrong-key".into();
        let error = rejected
            .route()?
            .test_connection()
            .expect_err("the provider rejects the wrong key");
        assert!(!error.to_string().contains("wrong-key"));

        let root = tempfile::tempdir()?;
        profiles.save(root.path())?;
        let restored = Profiles::read(root.path())?;
        assert_eq!(restored.items.len(), 2);
        assert_eq!(restored.selected, Some(1));
        let saved = std::fs::read_to_string(root.path().join("ai-providers.json"))?;
        assert!(!saved.contains("test-secret") && !saved.contains("primary-secret"));
        #[cfg(windows)]
        {
            assert!(restored.selected().unwrap().session_key == "test-secret");
            restored.route()?;
        }
        #[cfg(not(windows))]
        assert!(restored.route().is_err());
        use crate::{
            dialogue::Progress,
            dub_translation::{Provider, Work, process},
            subtitles::Cue,
        };
        let source = || Cue {
            start_ms: 120,
            end_ms: 1500,
            text: "Hello".into(),
        };
        let translated = process(
            vec![source()],
            Provider::Routed(profiles.route()?),
            Work::Translate,
            Default::default(),
            &Progress::default(),
        )?;
        assert_eq!(translated[0].text, "Tạm biệt");
        let revised = process(
            translated,
            Provider::Routed(profiles.route()?),
            Work::Review(vec![
                Cue {
                    start_ms: 0,
                    end_ms: 400,
                    text: "Overlapping previous line".into(),
                },
                source(),
            ]),
            Default::default(),
            &Progress::default(),
        );
        let mut default = profiles.clone();
        default.fallback = true;
        default.selected = None;
        default.save(root.path())?;
        assert!(Profiles::read(root.path())?.fallback);
        let answer = default
            .route()?
            .open()?
            .complete("Test the fallback.", "Hello".into())?;
        assert_eq!(answer, json!(["Tạm biệt"]).to_string());

        default.items[0].session_key.clear();
        default
            .route()?
            .open()?
            .complete("Skip a provider whose key is missing.", "Hello".into())?;
        let evidence = || crate::dub_translation::Evidence {
            lines: vec![crate::ocr::Line {
                start_ms: 0,
                end_ms: 700,
                text: "沈念".into(),
                subtitle: false,
                confidence: 99,
            }],
            speakers: vec![Some(2)],
            spoken_ms: vec![Some(3150)],
            vision: None,
        };
        let output = process(
            vec![source()],
            Provider::Routed(profiles.route()?),
            Work::Translate,
            evidence(),
            &Progress::default(),
        )?;
        process(
            output,
            Provider::Routed(profiles.route()?),
            Work::Review(vec![source()]),
            evidence(),
            &Progress::default(),
        )?;
        profiles.route()?.open()?.with_frames(
            "Test image transport",
            "mock".into(),
            vec![(200, "YWJj".into())],
        )?;
        let _ = stop.send(());
        server.join().expect("mock provider thread finished")?;

        let revised = revised?;
        assert_eq!(
            revised,
            vec![Cue {
                text: "Xin chào!".into(),
                ..source()
            }]
        );
        for phase in ["test", "translate", "review"] {
            let (headers, payload) = received.try_recv()?;
            assert_eq!(headers["authorization"], "Bearer test-secret");
            assert_eq!(payload["model"], "vendor/model");
            if phase == "review" {
                let content: Value =
                    serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap())?;
                assert_eq!(
                    content,
                    json!([{
                        "original": "Hello",
                        "draft": "Tạm biệt",
                        "available_ms": 1380,
                    }])
                );
            }
        }
        let (headers, payload) = received.try_recv()?;
        assert_eq!(headers["authorization"], "Bearer primary-secret");
        assert_eq!(payload["model"], "primary-model");
        for _ in 0..2 {
            let (headers, payload) = received.try_recv()?;
            assert_eq!(headers["authorization"], "Bearer test-secret");
            assert_eq!(payload["model"], "vendor/model");
        }
        for review in [false, true] {
            let (_, payload) = received.try_recv()?;
            let body: Value =
                serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap())?;
            let entry = &body["cues"][0];
            assert_eq!(entry["speaker"], 2);
            assert_eq!(entry["spoken_ms"], 3150);
            assert_eq!(entry["target_words"], 1);
            assert_eq!(entry["ocr"][0]["text"], "沈念");
            assert_eq!(entry["ocr"][0]["subtitle"], false);
            if review {
                assert_eq!(entry["cue"]["original"], "Hello");
                assert_eq!(entry["cue"]["draft"], "Tạm biệt");
            } else {
                assert_eq!(entry["cue"], "Hello");
            }
        }
        let (_, payload) = received.try_recv()?;
        assert_eq!(
            payload["messages"][1]["content"][2]["image_url"]["url"],
            "data:image/jpeg;base64,YWJj"
        );
        assert!(received.try_recv().is_err());
        Ok(())
    }
}
