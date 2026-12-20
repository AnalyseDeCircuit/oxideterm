// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_et::wire::{self, Event, Request};
use oxideterm_et_plugin::EtClient;
use std::{io, process::ExitCode};
use tokio::{
    io::{stdin, stdout},
    sync::{mpsc, watch},
};
use tokio_util::sync::CancellationToken;

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() != Some("--stdio".as_ref()) {
        return ExitCode::FAILURE;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let result = runtime.block_on(run_stdio());
    // Tokio's platform stdin reader may be blocked in a syscall when stdout
    // breaks or the ET peer closes. It must not hold up process exit.
    runtime.shutdown_background();
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

async fn run_stdio() -> io::Result<()> {
    let (mut input, mut output) = (stdin(), stdout());
    let start = match wire::read_frame::<_, Request>(&mut input).await {
        Ok(start) => start,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
        Err(error) => return Err(error),
    };
    let cancel = CancellationToken::new();
    let client = match EtClient::new(start, &cancel) {
        Ok(client) => client,
        Err(error) => {
            return wire::write_frame(&mut output, &Event::Failed(error.to_string())).await;
        }
    };
    wire::write_frame(
        &mut output,
        &Event::Ready {
            version: wire::PROTOCOL_VERSION,
        },
    )
    .await?;

    let (requests, commands) = mpsc::channel(16);
    let (outgoing, mut events) = mpsc::channel(16);
    let (shutdown, kill) = watch::channel(None);
    let engine = async {
        if let Err(error) = client
            .run(commands, kill, outgoing.clone(), cancel.clone())
            .await
        {
            outgoing
                .send(Event::Failed(error.to_string()))
                .await
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
        }
        drop(outgoing);
        Ok::<_, io::Error>(())
    };
    let write = async {
        while let Some(event) = events.recv().await {
            wire::write_frame(&mut output, &event).await?;
        }
        Ok::<_, io::Error>(())
    };
    let read = async {
        loop {
            match wire::read_frame::<_, Request>(&mut input).await {
                Ok(Request::Shutdown { kill_remote }) => {
                    let _ = shutdown.send(Some(kill_remote));
                    return std::future::pending::<io::Result<()>>().await;
                }
                Ok(request @ (Request::Input(_) | Request::Resize { .. })) => {
                    if requests.send(request).await.is_err() {
                        return std::future::pending().await;
                    }
                }
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Unexpected ET start request",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    };
    let duplex = async { tokio::try_join!(engine, write).map(|_| ()) };
    tokio::pin!(duplex);
    tokio::select! {
        result = read => {
            cancel.cancel();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), duplex).await;
            result
        }
        result = &mut duplex => result,
    }
}
