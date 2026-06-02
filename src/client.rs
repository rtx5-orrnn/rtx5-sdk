use crate::error::{Result, Rtx5Error};
use crate::types::ManagerLoginRequest;
use reqwest::{Client as HttpClient, Method};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tokio::sync::RwLock;
use url::Url;

#[derive(Debug, Clone)]
pub struct Rtx5Client {
    pub(crate) inner: Arc<Inner>,
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub(crate) http: HttpClient,
    pub(crate) base_url: Url,
    pub(crate) broker_id: Option<String>,
    pub(crate) manager_login: Option<String>,
    pub(crate) manager_password: Option<String>,
    pub(crate) server: Option<String>,
    pub(crate) session: RwLock<Option<Session>>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub broker_id: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Default)]
pub struct Rtx5ClientBuilder {
    base_url: Option<String>,
    broker_id: Option<String>,
    manager_login: Option<String>,
    manager_password: Option<String>,
    server: Option<String>,
    http: Option<HttpClient>,
}

impl Rtx5Client {
    pub fn builder() -> Rtx5ClientBuilder {
        Rtx5ClientBuilder::default()
    }

    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        Self::builder().base_url(base_url).build()
    }

    pub fn base_url(&self) -> &Url {
        &self.inner.base_url
    }

    pub async fn connect(&self) -> Result<Session> {
        let user = self
            .inner
            .manager_login
            .clone()
            .ok_or(Rtx5Error::MissingConfig("manager_login"))?;
        let password = self
            .inner
            .manager_password
            .clone()
            .ok_or(Rtx5Error::MissingConfig("manager_password"))?;
        let server = self
            .inner
            .server
            .clone()
            .ok_or(Rtx5Error::MissingConfig("server"))?;

        self.auth()
            .connect_manager(ManagerLoginRequest {
                user,
                password,
                server,
                broker_id: self.inner.broker_id.clone(),
            })
            .await
    }

    pub async fn disconnect(&self) -> Result<Value> {
        let response = self.get_with_session("/Disconnect", Vec::new()).await?;
        *self.inner.session.write().await = None;
        Ok(response)
    }

    pub async fn session(&self) -> Option<Session> {
        self.inner.session.read().await.clone()
    }

    pub async fn session_token(&self) -> Result<String> {
        self.session()
            .await
            .map(|session| session.token)
            .ok_or(Rtx5Error::NotConnected)
    }

    pub(crate) async fn save_session(&self, session: Session) {
        *self.inner.session.write().await = Some(session);
    }

    pub(crate) async fn get_with_session(
        &self,
        path: &str,
        mut query: Vec<(&str, String)>,
    ) -> Result<Value> {
        let token = self.session_token().await?;
        query.insert(0, ("id", token.clone()));
        self.request(Method::GET, path, query, None, Some(token))
            .await
    }

    pub(crate) async fn post_json_with_session(
        &self,
        path: &str,
        mut query: Vec<(&str, String)>,
        body: Value,
    ) -> Result<Value> {
        let token = self.session_token().await?;
        query.insert(0, ("id", token.clone()));
        self.request(Method::POST, path, query, Some(body), Some(token))
            .await
    }

    pub(crate) async fn request(
        &self,
        method: Method,
        path: &str,
        query: Vec<(&str, String)>,
        body: Option<Value>,
        bearer_token: Option<String>,
    ) -> Result<Value> {
        let url = self.url_for(path, &query)?;
        let mut request = self.inner.http.request(method, url);
        if let Some(token) = bearer_token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }

        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;

        if !status.is_success() {
            return Err(Rtx5Error::Api { status, body: text });
        }

        parse_response_text(&text)
    }

    pub(crate) fn url_for(&self, path: &str, query: &[(&str, String)]) -> Result<Url> {
        let mut url = self.inner.base_url.clone();
        let normalized_path = path.trim_start_matches('/');
        url.set_path(normalized_path);
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    pub(crate) fn token_from_value(value: &Value) -> Option<String> {
        value
            .get("access_token")
            .or_else(|| value.get("token"))
            .or_else(|| value.get("session_token"))
            .or_else(|| value.get("id"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    }

    pub(crate) fn broker_id_from_value(value: &Value) -> Option<String> {
        value
            .get("broker_id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    }
}

impl Rtx5ClientBuilder {
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    pub fn broker_id(mut self, broker_id: impl Into<String>) -> Self {
        self.broker_id = Some(broker_id.into());
        self
    }

    pub fn manager_login(mut self, manager_login: impl Into<String>) -> Self {
        self.manager_login = Some(manager_login.into());
        self
    }

    pub fn manager_password(mut self, manager_password: impl Into<String>) -> Self {
        self.manager_password = Some(manager_password.into());
        self
    }

    pub fn server(mut self, server: impl Into<String>) -> Self {
        self.server = Some(server.into());
        self
    }

    pub fn http_client(mut self, http: HttpClient) -> Self {
        self.http = Some(http);
        self
    }

    pub fn build(self) -> Result<Rtx5Client> {
        let base_url = self.base_url.ok_or(Rtx5Error::MissingConfig("base_url"))?;
        let mut base_url = Url::parse(&base_url)?;
        base_url.set_query(None);
        base_url.set_fragment(None);

        Ok(Rtx5Client {
            inner: Arc::new(Inner {
                http: self.http.unwrap_or_else(HttpClient::new),
                base_url,
                broker_id: self.broker_id,
                manager_login: self.manager_login,
                manager_password: self.manager_password,
                server: self.server,
                session: RwLock::new(None),
            }),
        })
    }
}

pub(crate) fn parse_response_text(text: &str) -> Result<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }

    match serde_json::from_str::<Value>(trimmed) {
        Ok(value) => Ok(value),
        Err(_) => {
            let mut map = Map::new();
            map.insert("token".to_string(), Value::String(trimmed.to_string()));
            map.insert("raw".to_string(), Value::String(trimmed.to_string()));
            Ok(Value::Object(map))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_url_with_query_params() {
        let client = Rtx5Client::new("https://broker.example.com").unwrap();
        let url = client
            .url_for(
                "/AccountCreate",
                &[
                    ("id", "token".to_string()),
                    ("Group", "demo/STD".to_string()),
                ],
            )
            .unwrap();

        assert_eq!(
            url.as_str(),
            "https://broker.example.com/AccountCreate?id=token&Group=demo%2FSTD"
        );
    }

    #[test]
    fn parses_plain_connect_token() {
        let value = parse_response_text("manager-session-token").unwrap();
        assert_eq!(
            Rtx5Client::token_from_value(&value).unwrap(),
            "manager-session-token"
        );
    }
}
