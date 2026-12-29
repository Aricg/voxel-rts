//! Runs the server: `voxel-relay [address:port]`.

use std::net::TcpListener;
use std::process::ExitCode;

use voxel_relay::{PORT, Server};

fn main() -> ExitCode {
    let address = std::env::args().nth(1);
    let address = address.unwrap_or(format!("127.0.0.1:{PORT}"));
    let server = match TcpListener::bind(&address).and_then(Server::start) {
        Ok(server) => server,
        Err(why) => {
            eprintln!("Cannot listen on {address}: {why}");
            return ExitCode::FAILURE;
        }
    };
    println!("Listening on {}", server.address());
    loop {
        std::thread::park();
    }
}
