// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `models` interface: list, inspect, stream and embed.

use isonomic_proto::models::{
    CatalogueEntry, DownloadModel, DownloadProgress, GetCatalogue, GetMaker, Maker, ModelChunk,
    ModelDetail, ModelInfo, RecommendModel, Recommendation, RemoveModel, StopReason, StreamRequest,
};
use isonomic_proto::providers::{
    AddProvider, EditProvider, ListProviders, ModelProvider, RemoveProvider, TestProvider,
};
use isonomic_proto::usage::{GetRemoteState, GetUsage, ModelUsage, SetRemote};
use isonomic_proto::{Call, Event, Reply, Token, WireError};

use crate::{Client, ClientError, Subscription};

/// Model calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Models {
    client: Client,
    token: Option<Token>,
}

impl Models {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    /// The models the caller may use. An app sees only what its manifest
    /// allows.
    pub async fn list(&self) -> Result<Vec<ModelInfo>, ClientError> {
        match self.call(Call::ModelsList).await? {
            Reply::Models(models) => Ok(models),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn info(&self, model: &str) -> Result<ModelDetail, ClientError> {
        let call = Call::ModelsInfo {
            model: model.to_string(),
        };
        match self.call(call).await? {
            Reply::Model(detail) => Ok(detail),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Start a chat completion. Chunks arrive on the returned stream.
    pub async fn stream(&self, request: StreamRequest) -> Result<ModelStream, ClientError> {
        let (reply, events) = self
            .client
            .open(self.token.clone(), Call::ModelsStream(request))
            .await?;
        let Reply::Stream { model, .. } = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        Ok(ModelStream {
            events,
            model,
            client: self.client.clone(),
            token: self.token.clone(),
            done: false,
        })
    }

    /// One vector per input, in order. `model: None` is the user's default
    /// embeddings model.
    pub async fn embed(
        &self,
        model: Option<&str>,
        input: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, ClientError> {
        let call = Call::ModelsEmbed {
            model: model.map(str::to_string),
            input,
        };
        match self.call(call).await? {
            Reply::Embeddings { vectors, .. } => Ok(vectors),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// Downloads and the first-model choice: the shell's alone.
impl Models {
    /// Fetch a local model's file. The engine owns the download: dropping
    /// the stream, or the window closing, leaves it running, and calling
    /// this again attaches to it.
    pub async fn download(&self, model: &str) -> Result<DownloadStream, ClientError> {
        let call = Call::ModelsDownload(DownloadModel {
            model: model.to_string(),
        });
        let (reply, events) = self.client.open(self.token.clone(), call).await?;
        let Reply::Downloading { total_bytes, .. } = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        Ok(DownloadStream {
            events,
            total_bytes,
            done: false,
            _client: self.client.clone(),
        })
    }

    /// Stop a model's download, for every window following it. Each of
    /// their streams ends with `outcome: cancelled`.
    pub async fn cancel_download(&self, model: &str) -> Result<(), ClientError> {
        let call = Call::ModelsDownloadCancel(DownloadModel {
            model: model.to_string(),
        });
        match self.call(call).await? {
            Reply::Cancelled {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The local model to start with on this machine, or on `profile`
    /// (`low`, `standard`, `high`). Below every local model's needs:
    /// `insufficient_memory`, with the numbers.
    pub async fn recommended(&self, profile: Option<&str>) -> Result<Recommendation, ClientError> {
        let call = Call::ModelsRecommended(RecommendModel {
            profile: profile.map(str::to_string),
        });
        match self.call(call).await? {
            Reply::Recommended(recommendation) => Ok(recommendation),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// The model setup's list and uninstall: the shell's alone.
impl Models {
    /// Every local model this machine could install or has installed, with
    /// its state and whether this machine's memory admits it.
    pub async fn catalogue(&self) -> Result<Vec<CatalogueEntry>, ClientError> {
        match self.call(Call::ModelsCatalogue(GetCatalogue {})).await? {
            Reply::Catalogue(entries) => Ok(entries),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Who trained a catalogue model, by the entry's `maker` id: its name,
    /// links and whether its logo may be shown. `not_found` for an id the
    /// engine does not know; an engine older than the call answers
    /// `unknown_method`.
    pub async fn maker(&self, id: &str) -> Result<Maker, ClientError> {
        let call = Call::ModelsMaker(GetMaker { id: id.to_string() });
        match self.call(call).await? {
            Reply::Maker(maker) => Ok(maker),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Delete an installed local model's file; it is `not_installed`
    /// after. Refused with `download_running` while it downloads (cancel
    /// first), `not_installed` when there is no file, `unknown_model` for
    /// no such model.
    pub async fn remove(&self, model: &str) -> Result<(), ClientError> {
        let call = Call::ModelsRemove(RemoveModel {
            id: model.to_string(),
        });
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// Remote model providers the person connects with their own key: the
/// shell's alone.
impl Models {
    /// Every provider the person connected. Never carries a key.
    pub async fn providers(&self) -> Result<Vec<ModelProvider>, ClientError> {
        match self.call(Call::ModelsProviders(ListProviders {})).await? {
            Reply::Providers(providers) => Ok(providers),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Connect a provider. The engine checks the key by listing the
    /// provider's models, keeps it in the computer's key store, and lists
    /// those models in [`list`](Self::list) as `remote`, under ids that
    /// start with the provider's id and a slash. `provider_refused`
    /// carries plain words to show as given; nothing was kept. The
    /// secret's `Debug` is redacted; never log the call as JSON.
    pub async fn add_provider(&self, add: AddProvider) -> Result<ModelProvider, ClientError> {
        match self.call(Call::ModelsProviderAdd(add)).await? {
            Reply::Provider(provider) => Ok(provider),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Disconnect a provider: the engine forgets its key and its models
    /// leave the list. `provider_not_found` for no such provider.
    pub async fn remove_provider(&self, id: &str) -> Result<(), ClientError> {
        let call = Call::ModelsProviderRemove(RemoveProvider { id: id.to_string() });
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// Checking and changing a provider, what remote models used, and the
/// person's switch for them: the shell's alone.
impl Models {
    /// List a provider's models again with the key the engine keeps for
    /// it. The answer is the provider as the try left it: `ready`, or
    /// `failed` with `error` in plain words. `provider_not_found` for no
    /// such provider.
    pub async fn test_provider(&self, id: &str) -> Result<ModelProvider, ClientError> {
        let call = Call::ModelsProviderTest(TestProvider { id: id.to_string() });
        match self.call(call).await? {
            Reply::Provider(provider) => Ok(provider),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Change a provider's name, URL or key in place; what is left out
    /// stays. A new `secret` replaces the kept key. `provider_refused`
    /// carries plain words to show as given, and nothing was changed. The
    /// secret's `Debug` is redacted; never log the call as JSON.
    pub async fn edit_provider(&self, edit: EditProvider) -> Result<ModelProvider, ClientError> {
        match self.call(Call::ModelsProviderEdit(edit)).await? {
            Reply::Provider(provider) => Ok(provider),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// What remote models used, one row per app, project and model: one
    /// app's rows, or everyone's when `app` is `None`.
    pub async fn usage(&self, app: Option<&str>) -> Result<Vec<ModelUsage>, ClientError> {
        let app = app.map(str::to_string);
        match self.call(Call::ModelsUsage(GetUsage { app })).await? {
            Reply::Usage(rows) => Ok(rows),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Turn every remote model on or off. Off refuses them with
    /// `remote_disabled` and ends each remote reply still streaming with
    /// its last chunk, `stop: cancelled`.
    pub async fn set_remote(&self, on: bool) -> Result<(), ClientError> {
        match self.call(Call::ModelsRemote(SetRemote { on })).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Whether remote models are on.
    pub async fn remote(&self) -> Result<bool, ClientError> {
        let call = Call::ModelsRemoteState(GetRemoteState {});
        match self.call(call).await? {
            Reply::RemoteState { on } => Ok(on),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// A model download, as one window follows it. Dropping it stops following;
/// the download goes on.
pub struct DownloadStream {
    events: Subscription,
    total_bytes: Option<u64>,
    done: bool,
    /// Keeps the connection up while the stream is followed.
    _client: Client,
}

impl std::fmt::Debug for DownloadStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "DownloadStream({}, {:?} bytes)",
            self.events.id(),
            self.total_bytes
        )
    }
}

impl DownloadStream {
    /// The file size; `None` when the engine does not know it yet.
    pub fn total_bytes(&self) -> Option<u64> {
        self.total_bytes
    }

    /// The next progress event. The last one has `outcome` set; after it,
    /// `None`. A dropped connection ends the stream with `Disconnected`:
    /// download again to attach once the engine is back. The engine ending
    /// it (`subscription_ended`) ends it with `ClientError::Ended`; the
    /// download itself may still run.
    pub async fn next(&mut self) -> Option<Result<DownloadProgress, ClientError>> {
        if self.done {
            return None;
        }
        loop {
            match self.events.next().await {
                Some(Event::DownloadProgress(progress)) => {
                    self.done = progress.outcome.is_some();
                    return Some(Ok(progress));
                }
                Some(Event::SubscriptionEnded(end)) => {
                    self.done = true;
                    return Some(Err(ClientError::Ended(end.reason)));
                }
                Some(_) => continue,
                None => {
                    self.done = true;
                    return Some(Err(match self.events.overflowed() {
                        true => ClientError::Overflowed,
                        false => ClientError::Disconnected,
                    }));
                }
            }
        }
    }
}

/// A running chat completion. Dropping it before the last chunk cancels it.
pub struct ModelStream {
    events: Subscription,
    model: String,
    client: Client,
    token: Option<Token>,
    done: bool,
}

impl ModelStream {
    /// The model the engine chose.
    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn subscription(&self) -> u64 {
        self.events.id()
    }

    /// The next chunk. The last one has `stop` set; after it, `None`. A
    /// dropped connection ends the stream with `Disconnected`; one left
    /// unread for more than [`crate::MAX_QUEUED`] chunks is cancelled and
    /// ends with `Overflowed`; the engine ending it without a last chunk
    /// (`subscription_ended`) ends it with `ClientError::Ended`.
    pub async fn next(&mut self) -> Option<Result<ModelChunk, ClientError>> {
        if self.done {
            return None;
        }
        loop {
            match self.events.next().await {
                Some(Event::ModelChunk(chunk)) => {
                    self.done = chunk.stop.is_some();
                    return Some(Ok(chunk));
                }
                Some(Event::SubscriptionEnded(end)) => {
                    self.done = true;
                    return Some(Err(ClientError::Ended(end.reason)));
                }
                Some(_) => continue,
                None => {
                    self.done = true;
                    return Some(Err(match self.events.overflowed() {
                        true => ClientError::Overflowed,
                        false => ClientError::Disconnected,
                    }));
                }
            }
        }
    }

    /// Ask the engine to stop. The stream still ends with its last chunk,
    /// whose `stop` is `cancelled`.
    pub async fn cancel(&self) -> Result<(), ClientError> {
        let call = Call::ModelsCancel {
            subscription: self.events.id(),
        };
        let connection = self.events.connection();
        match self
            .client
            .send_on(connection, self.token.clone(), call)
            .await?
        {
            Reply::Cancelled {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Read to the end and return the text. A stream that stopped with an
    /// error returns that error.
    pub async fn text(mut self) -> Result<String, ClientError> {
        let mut text = String::new();
        while let Some(chunk) = self.next().await {
            let chunk = chunk?;
            text.push_str(&chunk.text);
            if chunk.stop == Some(StopReason::Error) {
                let error = chunk.error.unwrap_or_else(|| {
                    WireError::new(isonomic_proto::ErrorCode::Internal, "the model failed")
                });
                return Err(ClientError::Engine(error));
            }
        }
        Ok(text)
    }
}

impl Drop for ModelStream {
    fn drop(&mut self) {
        // Closed already if it overflowed.
        if self.events.release() && !self.done {
            let call = Call::ModelsCancel {
                subscription: self.events.id(),
            };
            self.client
                .send_now(self.events.connection(), self.token.clone(), call);
        }
    }
}
