use std::net::SocketAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrcCommand {
    Action {
        text: String,
    },
    PrivateMsg {
        target: String,
        text: String,
    },
    Connect {
        addr: SocketAddr,
    },
    Nick {
        new_nick: String,
    },
    Topic {
        topic: String,
    },
    Join {
        channel: String,
        password: Option<String>,
    },
    Leave {
        channel: Option<String>,
    },
    Clear,
    Whois {
        target: String,
    },
    Nudge,
    Mass {
        text: String,
    },
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    Message(String),
    Command(IrcCommand),
    InvalidCommand(String),
}

pub fn parse_chat_input(raw: &str) -> ParsedInput {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return ParsedInput::Message(trimmed.to_string());
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or_default().to_ascii_lowercase();
    let rest = parts.next().map(str::trim).unwrap_or("");

    match cmd.as_str() {
        "/me" => {
            if rest.is_empty() {
                ParsedInput::InvalidCommand("Uso: /me <acción>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::Action {
                    text: rest.to_string(),
                })
            }
        }
        "/msg" | "/pm" => {
            let mut args = rest.splitn(2, char::is_whitespace);
            let target = args.next().unwrap_or("").trim();
            let text = args.next().map(str::trim).unwrap_or("");
            if target.is_empty() || text.is_empty() {
                ParsedInput::InvalidCommand("Uso: /msg <usuario_o_peer_id> <mensaje>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::PrivateMsg {
                    target: target.to_string(),
                    text: text.to_string(),
                })
            }
        }
        "/connect" => match rest.parse::<SocketAddr>() {
            Ok(addr) => ParsedInput::Command(IrcCommand::Connect { addr }),
            Err(_) => ParsedInput::InvalidCommand("Uso: /connect <IP:PUERTO>".to_string()),
        },
        "/nick" => {
            if rest.is_empty() || rest.len() > 32 {
                ParsedInput::InvalidCommand(
                    "Uso: /nick <nuevo_apodo> (1-32 caracteres)".to_string(),
                )
            } else {
                ParsedInput::Command(IrcCommand::Nick {
                    new_nick: rest.to_string(),
                })
            }
        }
        "/topic" => ParsedInput::Command(IrcCommand::Topic {
            topic: rest.to_string(),
        }),
        "/join" => {
            let mut args = rest.splitn(2, char::is_whitespace);
            let ch = args.next().unwrap_or("").trim();
            if ch.is_empty() {
                return ParsedInput::InvalidCommand("Uso: /join <#canal> [contraseña]".to_string());
            }
            let normalized = if ch.starts_with('#') {
                ch.to_string()
            } else {
                format!("#{ch}")
            };
            let password = args
                .next()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(ToString::to_string);
            ParsedInput::Command(IrcCommand::Join {
                channel: normalized,
                password,
            })
        }
        "/leave" | "/part" => {
            let ch = rest.split_whitespace().next().unwrap_or("").trim();
            let channel = if ch.is_empty() {
                None
            } else if ch.starts_with('#') {
                Some(ch.to_string())
            } else {
                Some(format!("#{ch}"))
            };
            ParsedInput::Command(IrcCommand::Leave { channel })
        }
        "/clear" => ParsedInput::Command(IrcCommand::Clear),
        "/whois" => {
            if rest.is_empty() {
                ParsedInput::InvalidCommand("Uso: /whois <usuario o peer_id>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::Whois {
                    target: rest.to_string(),
                })
            }
        }
        "/nudge" | "/beep" => ParsedInput::Command(IrcCommand::Nudge),
        "/mass" => {
            if rest.is_empty() {
                ParsedInput::InvalidCommand("Uso: /mass <mensaje para todos>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::Mass {
                    text: rest.to_string(),
                })
            }
        }
        "/help" => ParsedInput::Command(IrcCommand::Help),
        other => ParsedInput::InvalidCommand(format!(
            "Comando desconocido '{other}'. Usa /help para ver comandos."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_irc_commands() {
        assert_eq!(
            parse_chat_input("Hola a todos"),
            ParsedInput::Message("Hola a todos".to_string())
        );
        assert_eq!(
            parse_chat_input("/me prepara café"),
            ParsedInput::Command(IrcCommand::Action {
                text: "prepara café".to_string()
            })
        );
        assert_eq!(
            parse_chat_input("/join soporte clave123"),
            ParsedInput::Command(IrcCommand::Join {
                channel: "#soporte".to_string(),
                password: Some("clave123".to_string()),
            })
        );
        assert_eq!(
            parse_chat_input("/leave equipo"),
            ParsedInput::Command(IrcCommand::Leave {
                channel: Some("#equipo".to_string()),
            })
        );
        assert_eq!(
            parse_chat_input("/part"),
            ParsedInput::Command(IrcCommand::Leave { channel: None })
        );
        assert_eq!(
            parse_chat_input("/msg Nodo2 Hola en privado"),
            ParsedInput::Command(IrcCommand::PrivateMsg {
                target: "Nodo2".to_string(),
                text: "Hola en privado".to_string(),
            })
        );
        assert!(matches!(
            parse_chat_input("/nick"),
            ParsedInput::InvalidCommand(_)
        ));
    }
}
