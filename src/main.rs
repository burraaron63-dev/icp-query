use std::{env, net::SocketAddr, process::ExitCode};

use icp_query::{Config, router};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("icp-query: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut host = "127.0.0.1".to_owned();
    let mut port = 8000;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => host = args.next().ok_or("缺少监听地址")?,
            "--port" => {
                port = args
                    .next()
                    .ok_or("缺少端口")?
                    .parse::<u16>()
                    .map_err(|_| "端口无效")?
            }
            "--help" | "-h" => {
                println!("icp-query [--host 127.0.0.1] [--port 8000]");
                return Ok(());
            }
            _ => return Err(format!("未知参数 {arg}，请使用 --help 查看用法")),
        }
    }
    let config = Config::from_env()?;
    let app = router(config);
    let listener = TcpListener::bind((host.as_str(), port))
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "ICP 备案查询 http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| e.to_string())
}
