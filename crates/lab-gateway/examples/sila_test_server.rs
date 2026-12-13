//! A SiLA 2 server for interoperability tests: the gateway's server configuration with the standard
//! `UnobservableCommandTest` feature, served over TLS.
//!
//! Environment: `LAB_SILA_CERT` and `LAB_SILA_KEY` (paths to PEM files) and `LAB_SILA_UUID` (the UUID in the
//! certificate). It listens on a free port on 127.0.0.1 and prints `listening on <address>` once it is about to serve.

use std::error::Error;
use std::net::{SocketAddr, TcpListener};

use lab_gateway::servers::sila2::{self, ServerInfo, Tls};
use sila2_types::error::SiLaCommandError;
use sila2_types::{Request, Response};

mod unobservable_command_test {
    sila2_server::include_sila_feature!("unobservable_command_test");
    pub use unobservable_command_test_generated::*;
}

use unobservable_command_test::server::{
    UnobservableCommandTestFeature, UnobservableCommandTestSilaServer,
};
use unobservable_command_test::*;

/// The behaviour the feature definition describes, nothing more.
struct UnobservableCommands;

impl UnobservableCommandTestFeature for UnobservableCommands {
    async fn command_without_parameters_and_responses(
        &self,
        _request: Request<CommandWithoutParametersAndResponsesParameters>,
    ) -> Result<
        Response<CommandWithoutParametersAndResponsesResponses>,
        SiLaCommandError<
            CommandWithoutParametersAndResponsesError,
            CommandWithoutParametersAndResponsesParameter,
        >,
    > {
        Ok(CommandWithoutParametersAndResponsesResponses.into())
    }

    async fn convert_integer_to_string(
        &self,
        request: Request<ConvertIntegerToStringParameters>,
    ) -> Result<
        Response<ConvertIntegerToStringResponses>,
        SiLaCommandError<ConvertIntegerToStringError, ConvertIntegerToStringParameter>,
    > {
        let string_representation = request.get_ref().integer.to_string();
        Ok(ConvertIntegerToStringResponses {
            string_representation,
        }
        .into())
    }

    async fn join_integer_and_string(
        &self,
        request: Request<JoinIntegerAndStringParameters>,
    ) -> Result<
        Response<JoinIntegerAndStringResponses>,
        SiLaCommandError<JoinIntegerAndStringError, JoinIntegerAndStringParameter>,
    > {
        let JoinIntegerAndStringParameters { integer, string } = request.into_inner();
        Ok(JoinIntegerAndStringResponses {
            joined_parameters: format!("{integer}{string}"),
        }
        .into())
    }

    async fn split_string_after_first_character(
        &self,
        request: Request<SplitStringAfterFirstCharacterParameters>,
    ) -> Result<
        Response<SplitStringAfterFirstCharacterResponses>,
        SiLaCommandError<
            SplitStringAfterFirstCharacterError,
            SplitStringAfterFirstCharacterParameter,
        >,
    > {
        let string = request.into_inner().string;
        let mut chars = string.chars();
        let first_character = chars.next().map(String::from).unwrap_or_default();
        Ok(SplitStringAfterFirstCharacterResponses {
            first_character,
            remainder: chars.collect(),
        }
        .into())
    }
}

fn env(name: &str) -> Result<String, Box<dyn Error>> {
    std::env::var(name).map_err(|error| format!("{name}: {error}").into())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let info = ServerInfo {
        name: "lab SiLA test server".into(),
        server_type: "LabGateway".into(),
        uuid: env("LAB_SILA_UUID")?.parse()?,
        description: "The lab gateway's SiLA 2 server with the standard test features".into(),
        version: "0.1.0".into(),
        vendor_url: "https://github.com/daconjurer/lab".into(),
    };
    let tls = Tls {
        cert_pem: std::fs::read_to_string(env("LAB_SILA_CERT")?)?,
        key_pem: std::fs::read_to_string(env("LAB_SILA_KEY")?)?,
    };
    let server = sila2::server(&info, tls)?
        .add_feature(UnobservableCommandTestSilaServer::new(UnobservableCommands))?;

    // ponytail: sila_rust's `serve` takes an address, not a listener, so the free port is found by binding and
    // releasing it; another process could take it in between. Pass a listener once sila_rust accepts one.
    let address: SocketAddr = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    println!("listening on {address}");
    server.serve(address).await?;
    Ok(())
}
