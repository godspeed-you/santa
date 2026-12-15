//! Load generator for resource measurements (not shipped).
//!
//!   loadgen import-many <socket> <count>          sequential generic imports, latency stats
//!   loadgen draft-all <socket> <repo> <channel>   put every generic artifact into a draft
//!   loadgen download <port> <path> <streams> <sha256hex>
//!   loadgen list <socket>                         paginate all artifacts (page size 1000)

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

fn http_unix(sock: &str, req: &[u8]) -> (u16, Vec<u8>) {
    let mut c = UnixStream::connect(sock).expect("connect");
    c.set_read_timeout(Some(Duration::from_secs(600))).unwrap();
    c.write_all(req).unwrap();
    let mut b = Vec::new();
    c.read_to_end(&mut b).unwrap();
    let split = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let st = String::from_utf8_lossy(&b[..split])
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (st, b[split + 4..].to_vec())
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "import-many" => {
            let n: usize = a[2].parse().unwrap();
            let mut lat = Vec::with_capacity(n);
            let t0 = Instant::now();
            for i in 0..n {
                let body = format!("synthetic artifact {i}\n");
                let req = format!(
                    "POST /v1/artifacts?format=generic&name=bulk-{i}&version=1.0&variant=any&filename=bulk-{i}.bin HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let t = Instant::now();
                let (st, b) = http_unix(&a[1], req.as_bytes());
                assert!(
                    st == 201 || st == 200,
                    "{st} {}",
                    String::from_utf8_lossy(&b)
                );
                lat.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let total = t0.elapsed().as_secs_f64();
            println!(
                "{{\"imports\":{n},\"seconds\":{total:.2},\"per_second\":{:.1},\"p50_ms\":{:.2},\"p95_ms\":{:.2}}}",
                n as f64 / total,
                pct(&mut lat.clone(), 0.5),
                pct(&mut lat, 0.95)
            );
        }
        "list" => {
            let mut cursor = String::new();
            let (mut pages, mut items) = (0, 0);
            let t0 = Instant::now();
            loop {
                let q = if cursor.is_empty() {
                    "/v1/artifacts?limit=5000".to_string()
                } else {
                    format!("/v1/artifacts?limit=5000&cursor={cursor}")
                };
                let (st, b) = http_unix(
                    &a[1],
                    format!("GET {q} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
                );
                assert_eq!(st, 200);
                let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
                let n = v["items"].as_array().unwrap().len();
                assert!(n <= 1000, "page size must be capped at 1000");
                items += n;
                pages += 1;
                match v["next_cursor"].as_str() {
                    Some(c) => cursor = c.to_string(),
                    None => break,
                }
            }
            println!(
                "{{\"pages\":{pages},\"items\":{items},\"seconds\":{:.2}}}",
                t0.elapsed().as_secs_f64()
            );
        }
        "draft-all" => {
            let mut members = Vec::new();
            let mut cursor = String::new();
            loop {
                let q = if cursor.is_empty() {
                    "/v1/artifacts?limit=1000&format=generic".to_string()
                } else {
                    format!("/v1/artifacts?limit=1000&format=generic&cursor={cursor}")
                };
                let (_, b) = http_unix(
                    &a[1],
                    format!("GET {q} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
                );
                let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
                for it in v["items"].as_array().unwrap() {
                    members.push(serde_json::json!({"sha256": it["sha256"], "placement": ""}));
                }
                match v["next_cursor"].as_str() {
                    Some(c) => cursor = c.to_string(),
                    None => break,
                }
            }
            let path = format!("/v1/repositories/{}/channels/{}/draft", a[2], a[3]);
            let (_, b) = http_unix(
                &a[1],
                format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
            );
            let rev = serde_json::from_slice::<serde_json::Value>(&b).unwrap()["revision"].clone();
            let body =
                serde_json::json!({"expected_revision": rev, "members": members}).to_string();
            let t = Instant::now();
            let (st, b) = http_unix(&a[1], format!("PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            assert_eq!(st, 200, "{}", String::from_utf8_lossy(&b));
            println!(
                "{{\"draft_members\":{},\"put_seconds\":{:.2},\"body_bytes\":{}}}",
                members.len(),
                t.elapsed().as_secs_f64(),
                body.len()
            );
        }
        "download" => {
            // Every stream must either complete with the expected digest or be
            // refused with HTTP 503 (admission control); anything else is an
            // error. Prints counts; exits non-zero unless all streams succeed
            // or `allow-refusals` is given and the only failures are 503s.
            let port: u16 = a[1].parse().unwrap();
            let path = a[2].clone();
            let streams: usize = a[3].parse().unwrap();
            let want = a[4].clone();
            let allow_refusals = a.get(5).map(|s| s == "allow-refusals").unwrap_or(false);
            let t0 = Instant::now();
            enum Outcome {
                Done(String, u64, f64),
                Refused,
                Error(String),
            }
            let hs: Vec<_> = (0..streams)
                .map(|_| {
                    let path = path.clone();
                    std::thread::spawn(move || -> Outcome {
                        use sha2::Digest;
                        let t = Instant::now();
                        let run = || -> std::io::Result<Outcome> {
                            let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
                            s.write_all(
                                format!(
                                    "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
                                )
                                .as_bytes(),
                            )?;
                            let mut r = std::io::BufReader::with_capacity(1 << 16, s);
                            let mut head = Vec::new();
                            while !head.ends_with(b"\r\n\r\n") {
                                let mut b = [0u8; 1];
                                r.read_exact(&mut b)?;
                                head.push(b[0]);
                            }
                            if head.starts_with(b"HTTP/1.1 503") {
                                return Ok(Outcome::Refused);
                            }
                            if !head.starts_with(b"HTTP/1.1 200") {
                                return Ok(Outcome::Error(
                                    String::from_utf8_lossy(&head[..head.len().min(40)]).into(),
                                ));
                            }
                            let mut h = sha2::Sha256::new();
                            let mut buf = vec![0u8; 1 << 16];
                            let mut n = 0u64;
                            loop {
                                let k = r.read(&mut buf)?;
                                if k == 0 {
                                    break;
                                }
                                h.update(&buf[..k]);
                                n += k as u64;
                            }
                            Ok(Outcome::Done(
                                santa::util::hex(&h.finalize()),
                                n,
                                t.elapsed().as_secs_f64(),
                            ))
                        };
                        run().unwrap_or_else(|e| Outcome::Error(e.to_string()))
                    })
                })
                .collect();
            let res: Vec<Outcome> = hs.into_iter().map(|h| h.join().unwrap()).collect();
            let total = t0.elapsed().as_secs_f64();
            let done: Vec<(&String, u64, f64)> = res
                .iter()
                .filter_map(|o| match o {
                    Outcome::Done(d, n, t) => Some((d, *n, *t)),
                    _ => None,
                })
                .collect();
            let refused = res.iter().filter(|o| matches!(o, Outcome::Refused)).count();
            let errors: Vec<&String> = res
                .iter()
                .filter_map(|o| match o {
                    Outcome::Error(e) => Some(e),
                    _ => None,
                })
                .collect();
            let ok = !done.is_empty() && done.iter().all(|r| *r.0 == want);
            let bytes: u64 = done.iter().map(|r| r.1).sum();
            let mut lat: Vec<f64> = done.iter().map(|r| r.2).collect();
            println!(
                "{{\"streams\":{streams},\"completed\":{},\"refused_503\":{refused},\"errors\":{},\"all_hashes_correct\":{ok},\"bytes\":{bytes},\"seconds\":{total:.2},\"aggregate_MiB_s\":{:.1},\"p50_s\":{:.2},\"p95_s\":{:.2}}}",
                done.len(),
                errors.len(),
                bytes as f64 / total / 1048576.0,
                pct(&mut lat.clone(), 0.5),
                pct(&mut lat, 0.95)
            );
            if let Some(e) = errors.first() {
                eprintln!("loadgen: first stream error: {e}");
            }
            let success = ok && errors.is_empty() && (refused == 0 || allow_refusals);
            if !success {
                std::process::exit(1);
            }
        }
        _ => panic!("unknown command"),
    }
}
