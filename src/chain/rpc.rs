//! Single JSON-RPC requests. Providers may throttle reads even on an archive node.
use super::{Chain, check, hash};
use anyhow::{Context, Result, bail, ensure};
use ethabi::{ParamType, Token};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) enum RpcError {
    Range,
    Provider(String),
}
impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Range => f.write_str("Ethereum RPC log range too large"),
            Self::Provider(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for RpcError {}

type Call<'a> = (&'a str, &'static str, String);
const MULTICALL: &str = "0xca11bde05977b3631167028862be2a173976ca11";

impl Chain {
    fn wait_until(&self, deadline: Instant) -> Result<()> {
        loop {
            check(&self.stop)?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(100)));
        }
    }

    pub(super) fn rpc(&self, method: &str, params: Value) -> Result<Value> {
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        for attempt in 0..=4 {
            check(&self.stop)?;
            // After a throttle, pace the rest of this lookup, including ownership and metadata.
            let next = *self.next_request.lock().unwrap();
            if let Some(next) = next {
                self.wait_until(next)?;
                *self.next_request.lock().unwrap() =
                    Some(Instant::now() + Duration::from_millis(550));
            }
            let mut res = match self
                .agent
                .post(&self.url)
                .config()
                .http_status_as_error(false)
                .build()
                .send_json(&request)
            {
                Ok(res) => res,
                Err(ureq::Error::Timeout(_)) if method == "eth_getLogs" => bail!(RpcError::Range),
                Err(_) => bail!(RpcError::Provider(
                    "Ethereum RPC request failed. Check Settings.".into()
                )),
            };
            let status = res.status().as_u16();
            let after = res
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            if matches!(status, 401 | 403) {
                bail!(RpcError::Provider(format!(
                    "Ethereum RPC denied access (HTTP {status}). Check your key and quota."
                )));
            }
            if method == "eth_getLogs" && matches!(status, 413 | 504) {
                bail!(RpcError::Range);
            }
            let mut v = res
                .body_mut()
                .with_config()
                .limit(32 << 20)
                .read_json::<Value>();
            let error = v.as_ref().ok().and_then(|v| v.get("error"));
            let message = error
                .and_then(|e| e["message"].as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let code = error.and_then(|e| e["code"].as_i64());
            let throttled = status == 429
                || code == Some(429)
                || [
                    "rate limit",
                    "rate-limit",
                    "too many requests",
                    "requests per second",
                ]
                .iter()
                .any(|s| message.contains(s));
            if throttled || matches!(status, 502..=504) {
                if attempt == 4 || after.is_some_and(|s| s > 30) {
                    let reason = if throttled {
                        "Rate limit reached. Retry later or check your RPC quota."
                    } else {
                        "Provider unavailable. Retry later."
                    };
                    bail!(RpcError::Provider(format!("Ethereum RPC · {reason}")));
                }
                let delay = Duration::from_millis(600 << attempt)
                    .max(Duration::from_secs(after.unwrap_or(0)));
                *self.next_request.lock().unwrap() = Some(Instant::now() + delay);
                continue;
            }
            if method == "eth_getLogs"
                && (code == Some(-32005)
                    || [
                        "block range",
                        "blockrange",
                        "too many results",
                        "query returned more",
                        "narrow your filter",
                        "response size",
                        "limit the query",
                        "blocks per",
                        "query timeout",
                        "timed out",
                        "range limit",
                        "range is too",
                        "maximum block",
                        "limit exceeded for this query",
                    ]
                    .iter()
                    .any(|s| message.contains(s))
                    || matches!(v, Err(ureq::Error::BodyExceedsLimit(_))))
            {
                bail!(RpcError::Range);
            }
            // Never include the endpoint, the response body or provider-supplied URLs in notices.
            if error.is_some()
                && method == "eth_call"
                && (code == Some(3)
                    || message.contains("revert")
                    || message.contains("out of gas")
                    || message.contains("invalid opcode"))
            {
                bail!("Contract call reverted");
            }
            if status != 200 || error.is_some() {
                let reason = code.map_or_else(|| format!("HTTP {status}"), |n| format!("RPC {n}"));
                bail!(RpcError::Provider(format!(
                    "Ethereum RPC rejected {method} ({reason})"
                )));
            }
            let v = v
                .as_mut()
                .map_err(|_| RpcError::Provider("Invalid Ethereum RPC response".into()))?;
            return v
                .get_mut("result")
                .map(Value::take)
                .ok_or_else(|| RpcError::Provider("Missing Ethereum RPC result".into()).into());
        }
        unreachable!()
    }

    // One read-only eth_call on mainnet, including on gateways without JSON-RPC batches.
    fn aggregate(&self, calls: &[Call<'_>]) -> Result<Vec<Result<Vec<u8>>>> {
        let args = calls
            .iter()
            .map(|(address, sig, arg)| {
                Ok(Token::Tuple(vec![
                    Token::Address(address.parse()?),
                    Token::Bool(true),
                    Token::Bytes(hex::decode(format!("{}{arg}", &hash(sig.as_bytes())[..8]))?),
                ]))
            })
            .collect::<Result<Vec<_>>>()?;
        let data = hex::encode(ethabi::encode(&[Token::Array(args)]));
        let raw = self.call(MULTICALL, "aggregate3((address,bool,bytes)[])", &data)?;
        let result = ParamType::Tuple(vec![ParamType::Bool, ParamType::Bytes]);
        let rows = ethabi::decode(&[ParamType::Array(Box::new(result))], &raw)?
            .remove(0)
            .into_array()
            .context("Missing contract results")?;
        ensure!(rows.len() == calls.len(), "Incomplete contract results");
        Ok(rows
            .into_iter()
            .map(|row| {
                let mut pair = row.into_tuple().context("Invalid contract result")?;
                ensure!(pair[0] == Token::Bool(true), "Contract call reverted");
                let data = pair
                    .remove(1)
                    .into_bytes()
                    .context("Invalid contract data")?;
                ensure!(data.len() >= 32, "Empty contract response");
                Ok(data)
            })
            .collect())
    }

    pub(super) fn read_many(&self, calls: &[Call<'_>]) -> Result<Vec<Result<Vec<u8>>>> {
        if calls.len() >= 4 {
            match self.aggregate(calls) {
                Ok(results) => return Ok(results),
                Err(e) if e.is::<RpcError>() => return Err(e),
                Err(_) => {} // Unsupported aggregator or a call exceeded the gas cap.
            }
        }
        let mut results = Vec::with_capacity(calls.len());
        for (addr, sig, arg) in calls {
            match self.call(addr, sig, arg) {
                Err(e) if e.is::<RpcError>() => return Err(e),
                result => results.push(result),
            }
        }
        Ok(results)
    }
}
