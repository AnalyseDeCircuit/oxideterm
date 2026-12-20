// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::cli_companion::CLI_COMPANION_COMMAND_NAME;
#[derive(serde::Serialize)]
struct PublicMcpStdioEnvironment<'a> {
    #[serde(rename = "OXIDETERM_MCP_TOKEN")]
    credential: &'a str,
}

#[derive(serde::Serialize)]
struct PublicMcpStdioConfig<'a> {
    command: &'static str,
    args: [&'static str; 2],
    env: PublicMcpStdioEnvironment<'a>,
}

pub fn public_mcp_stdio_json(credential: &str) -> zeroize::Zeroizing<String> {
    // Borrow the credential during serialization so the JSON output is the only temporary copy.
    zeroize::Zeroizing::new(
        serde_json::to_string_pretty(&PublicMcpStdioConfig {
            command: CLI_COMPANION_COMMAND_NAME,
            args: ["mcp", "bridge"],
            env: PublicMcpStdioEnvironment { credential },
        })
        .expect("serializing the stdio MCP configuration cannot fail"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdio_mcp_json_escapes_the_one_time_credential() {
        let credential = "credential-with-\"quote\\slash";
        let config = public_mcp_stdio_json(credential);
        let value: serde_json::Value =
            serde_json::from_str(&config).expect("parse generated stdio MCP configuration");

        assert_eq!(value["command"], CLI_COMPANION_COMMAND_NAME);
        assert_eq!(value["args"], serde_json::json!(["mcp", "bridge"]));
        assert_eq!(value["env"]["OXIDETERM_MCP_TOKEN"], credential);
    }
}
