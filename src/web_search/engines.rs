//! Tavily / Brave / Baidu / SearxNG 的请求与响应解析及工厂。

use super::*;

/// Tavily（https://tavily.com，面向 LLM 的搜索 API，Bearer 鉴权）。
pub struct TavilyEngine {
    pub api_key: String,
    pub base_url: String,
    pub transport: Transport,
}

#[derive(Deserialize)]
struct TavilyResponse {
    #[serde(default)]
    results: Vec<TavilyResult>,
    #[serde(default)]
    detail: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct TavilyResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    score: Option<f64>,
}

pub fn parse_tavily_response(body: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
    let resp: TavilyResponse = serde_json::from_str(body).context("Tavily 响应不是合法 JSON")?;
    if let Some(detail) = &resp.detail {
        if resp.results.is_empty() {
            return Err(anyhow!("Tavily 返回错误: {detail}"));
        }
    }
    Ok(resp
        .results
        .into_iter()
        .take(max_results as usize)
        .map(|r| WebSearchHit {
            title: r.title,
            url: r.url,
            score: r.score,
            snippet: truncate_chars(&r.content, SNIPPET_CAP),
        })
        .collect())
}

impl WebSearchEngine for TavilyEngine {
    fn search(&self, query: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
        if self.api_key.trim().is_empty() {
            return Err(anyhow!("Tavily API key 未配置"));
        }
        let req = SearchRequest {
            url: self.base_url.clone(),
            method: "POST",
            headers: vec![(
                "Authorization".to_string(),
                format!("Bearer {}", self.api_key),
            )],
            json_body: Some(serde_json::json!({
                "query": query,
                "max_results": max_results,
                "search_depth": "basic",
                "include_answer": false,
            })),
        };
        let body = self.transport.fetch(&req)?;
        parse_tavily_response(&body, max_results)
    }
}

// ── Brave Search ───────────────────────────────────────────────

/// Brave Search（https://brave.com/search/api，`X-Subscription-Token` 鉴权）。
pub struct BraveEngine {
    pub api_key: String,
    pub base_url: String,
    pub transport: Transport,
}

#[derive(Deserialize)]
struct BraveResponse {
    #[serde(default)]
    web: Option<BraveWeb>,
}

#[derive(Deserialize)]
struct BraveWeb {
    #[serde(default)]
    results: Vec<BraveResult>,
}

#[derive(Deserialize)]
struct BraveResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    description: String,
}

pub fn parse_brave_response(body: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
    let resp: BraveResponse = serde_json::from_str(body).context("Brave 响应不是合法 JSON")?;
    let results = resp.web.map(|w| w.results).unwrap_or_default();
    Ok(results
        .into_iter()
        .take(max_results as usize)
        .map(|r| WebSearchHit {
            title: r.title,
            url: r.url,
            score: None,
            snippet: truncate_chars(&r.description, SNIPPET_CAP),
        })
        .collect())
}

impl WebSearchEngine for BraveEngine {
    fn search(&self, query: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
        if self.api_key.trim().is_empty() {
            return Err(anyhow!("Brave API key 未配置"));
        }
        let sep = if self.base_url.contains('?') {
            "&"
        } else {
            "?"
        };
        let url = format!(
            "{}{}q={}&count={}",
            self.base_url,
            sep,
            urlencoding_simple(query),
            max_results
        );
        let req = SearchRequest {
            url,
            method: "GET",
            headers: vec![
                ("X-Subscription-Token".to_string(), self.api_key.clone()),
                ("Accept".to_string(), "application/json".to_string()),
            ],
            json_body: None,
        };
        let body = self.transport.fetch(&req)?;
        parse_brave_response(&body, max_results)
    }
}

// ── SearxNG ────────────────────────────────────────────────────

/// SearxNG（自托管元搜索，`format=json`，无需 API key）。
pub struct SearxngEngine {
    pub base_url: String,
    pub transport: Transport,
}

#[derive(Deserialize)]
struct SearxngResponse {
    #[serde(default)]
    results: Vec<SearxngResult>,
}

#[derive(Deserialize)]
struct SearxngResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    score: Option<f64>,
}

pub fn parse_searxng_response(body: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
    let resp: SearxngResponse = serde_json::from_str(body).context("SearxNG 响应不是合法 JSON")?;
    Ok(resp
        .results
        .into_iter()
        .take(max_results as usize)
        .map(|r| WebSearchHit {
            title: r.title,
            url: r.url,
            score: r.score,
            snippet: truncate_chars(&r.content, SNIPPET_CAP),
        })
        .collect())
}

impl WebSearchEngine for SearxngEngine {
    fn search(&self, query: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
        if self.base_url.trim().is_empty() {
            return Err(anyhow!("SearxNG 地址未配置"));
        }
        let base = self.base_url.trim_end_matches('/');
        let url = format!("{base}/search?q={}&format=json", urlencoding_simple(query));
        let req = SearchRequest {
            url,
            method: "GET",
            headers: vec![("Accept".to_string(), "application/json".to_string())],
            json_body: None,
        };
        let body = self.transport.fetch(&req)?;
        parse_searxng_response(&body, max_results)
    }
}

// Baidu Qianfan web search: https://ai.baidu.com/ai-doc/AppBuilder/pmaxd1hvy
pub struct BaiduEngine {
    pub api_key: String,
    pub base_url: String,
    pub transport: Transport,
}

#[derive(Deserialize)]
struct BaiduResponse {
    references: Vec<BaiduReference>,
}

#[derive(Deserialize)]
struct BaiduReference {
    title: String,
    url: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    rerank_score: Option<f64>,
}

fn parse_baidu_response(body: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
    let value: serde_json::Value =
        serde_json::from_str(body).context("Baidu search returned invalid JSON")?;
    if value
        .get("code")
        .is_some_and(|code| !code.is_null() && code != "0" && code != 0)
    {
        return Err(anyhow!("Baidu search API error: {}", value["code"]));
    }
    let response: BaiduResponse =
        serde_json::from_value(value).context("Baidu search response missing valid references")?;
    Ok(response
        .references
        .into_iter()
        .take(max_results as usize)
        .map(|r| WebSearchHit {
            title: r.title,
            url: r.url,
            score: r.rerank_score,
            snippet: truncate_chars(r.content.as_deref().unwrap_or_default(), SNIPPET_CAP),
        })
        .collect())
}

impl WebSearchEngine for BaiduEngine {
    fn search(&self, query: &str, max_results: u32) -> Result<Vec<WebSearchHit>> {
        let request = SearchRequest {
            url: self.base_url.clone(),
            method: "POST",
            headers: vec![("Authorization".into(), format!("Bearer {}", self.api_key))],
            json_body: Some(serde_json::json!({
                "messages": [{"role": "user", "content": query}],
                "search_source": "baidu_search_v2",
                "resource_type_filter": [{"type": "web", "top_k": max_results.clamp(1, 50)}]
            })),
        };
        parse_baidu_response(&self.transport.fetch(&request)?, max_results)
    }
}

// ── 工厂与工具 ─────────────────────────────────────────────────

/// 按引擎标识构建引擎实例（统一注入传输层，DoH 三态由 `settings` 决定）。
/// `engine` 取值：`tavily` | `brave` | `baidu` | `searxng`；未知值报错。
pub fn build_engine(
    engine: &str,
    api_key: &str,
    base_url: &str,
    settings: &crate::storage::NetworkSettings,
    timeout: Duration,
) -> Result<Box<dyn WebSearchEngine>> {
    let transport = Transport::new(settings, timeout);
    match engine {
        "baidu" => Ok(Box::new(BaiduEngine {
            api_key: api_key.into(),
            base_url: if base_url.trim().is_empty() {
                "https://qianfan.baidubce.com/v2/ai_search/web_search".into()
            } else {
                base_url.into()
            },
            transport,
        })),
        "tavily" => Ok(Box::new(TavilyEngine {
            api_key: api_key.to_string(),
            base_url: if base_url.trim().is_empty() {
                "https://api.tavily.com/search".to_string()
            } else {
                base_url.to_string()
            },
            transport,
        })),
        "brave" => Ok(Box::new(BraveEngine {
            api_key: api_key.to_string(),
            base_url: if base_url.trim().is_empty() {
                "https://api.search.brave.com/res/v1/web/search".to_string()
            } else {
                base_url.to_string()
            },
            transport,
        })),
        "searxng" => Ok(Box::new(SearxngEngine {
            base_url: base_url.to_string(),
            transport,
        })),
        other => Err(anyhow!("未知的搜索引擎：{other}")),
    }
}

/// 引擎是否需要 API key（SearxNG 自托管不需要）。
pub fn engine_needs_api_key(engine: &str) -> bool {
    matches!(engine, "tavily" | "brave" | "baidu")
}

#[cfg(test)]
mod baidu_tests {
    use super::*;

    #[test]
    fn baidu_errors_are_not_empty_results_and_references_keep_sources() {
        for body in [
            r#"{"code":"InvalidAPIKey","message":"denied"}"#,
            "{}",
            "<html>blocked</html>",
        ] {
            assert!(parse_baidu_response(body, 5).is_err());
        }
        assert!(
            parse_baidu_response(r#"{"references":[]}"#, 5)
                .unwrap()
                .is_empty()
        );
        let body = serde_json::json!({"references":[
            {"title":"公告", "url":"https://example.org/news", "content":"事实".repeat(150), "rerank_score":0.9},
            {"title":"另一条", "url":"https://example.org/other", "content":null}
        ]});
        let hits = parse_baidu_response(&body.to_string(), 1).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.org/news");
        assert_eq!(hits[0].score, Some(0.9));
        assert_eq!(hits[0].snippet.chars().count(), SNIPPET_CAP + 1);
    }

    #[test]
    fn baidu_factory_sends_authenticated_web_only_request() {
        use std::io::{BufRead, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline);
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = std::io::BufReader::new(&stream);
            let mut headers = String::new();
            let mut size = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    size = value.trim().parse::<usize>().unwrap();
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with("POST /search HTTP/1.1"));
            assert!(
                headers
                    .to_lowercase()
                    .contains("authorization: bearer fixture-key")
            );
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["messages"][0]["content"], "重组公告");
            assert_eq!(body["search_source"], "baidu_search_v2");
            assert_eq!(
                body["resource_type_filter"],
                serde_json::json!([{"type":"web","top_k":3}])
            );
            let response = r#"{"references":[{"title":"公告","url":"https://example.org/news","content":"原始摘要"}]}"#;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
        });
        let engine = build_engine(
            "baidu",
            "fixture-key",
            &url,
            &crate::storage::NetworkSettings::default(),
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(engine_needs_api_key("baidu"));
        let hits = engine.search("重组公告", 3).unwrap();
        server.join().unwrap();
        assert_eq!(hits[0].title, "公告");
        assert_eq!(hits[0].snippet, "原始摘要");
    }
}
