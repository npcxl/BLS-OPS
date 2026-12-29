//! Explicit opt-in proxy shared by newly constructed clients.
use reqwest::{ClientBuilder, NoProxy, Proxy, Url};
use std::sync::RwLock;
static PROXY: RwLock<Option<Proxy>> = RwLock::new(None);
pub fn configure(raw: &str, bypass: &str) -> Result<(), &'static str> {
    let proxy = if raw.trim().is_empty() {
        None
    } else {
        let url = Url::parse(raw.trim()).map_err(|_| "请填写完整代理地址")?;
        if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !matches!(url.path(), "" | "/")
        {
            return Err("请填写不含账号、密码和路径的 HTTP、HTTPS 或 SOCKS5 代理地址");
        }
        let list = format!("localhost,127.0.0.1,::1,{}", bypass.replace('，', ","));
        Some(
            Proxy::all(url)
                .map_err(|_| "代理地址无效")?
                .no_proxy(NoProxy::from_string(&list)),
        )
    };
    *PROXY.write().map_err(|_| "无法写入代理配置")? = proxy;
    Ok(())
}
pub fn apply(builder: ClientBuilder) -> ClientBuilder {
    if let Some(proxy) = PROXY.read().ok().and_then(|p| p.clone()) {
        builder.no_proxy().proxy(proxy)
    } else {
        builder
    }
}
#[test]
fn rejects_embedded_credentials() {
    assert!(configure("https://user:pass@example.org", "").is_err());
    assert!(configure("file:///tmp/file", "").is_err());
}
