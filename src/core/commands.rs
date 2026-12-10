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
    Poll {
        question: String,
        options: Vec<String>,
    },
    Dnd {
        minutes: Option<u32>,
    },
    Call,
    Search {
        query: String,
    },
    ClipboardShare,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    Message(String),
    Command(IrcCommand),
    InvalidCommand(String),
}

fn parse_quoted_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut saw_quote = false;
    for ch in input.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            saw_quote = true;
            if !in_quotes {
                let t = cur.trim().to_string();
                if !t.is_empty() {
                    out.push(t);
                }
                cur.clear();
            }
        } else if !in_quotes && ch == '|' {
            let t = cur.trim().to_string();
            if !t.is_empty() {
                out.push(t);
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    if !saw_quote && out.len() <= 1 {
        // Permite separar por ';' como alternativa rápida sin comillas
        let semi: Vec<String> = input
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if semi.len() >= 3 {
            return semi;
        }
    }
    out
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
        "/poll" => {
            let tokens = parse_quoted_tokens(rest);
            if tokens.len() < 3 {
                ParsedInput::InvalidCommand(
                    "Uso: /poll \"Pregunta\" \"Opción 1\" \"Opción 2\" (o separa con ';')"
                        .to_string(),
                )
            } else {
                let question = tokens[0].clone();
                let options: Vec<String> = tokens[1..].iter().take(4).cloned().collect();
                ParsedInput::Command(IrcCommand::Poll { question, options })
            }
        }
        "/dnd" => {
            let mins = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u32>().ok());
            ParsedInput::Command(IrcCommand::Dnd { minutes: mins })
        }
        "/call" => ParsedInput::Command(IrcCommand::Call),
        "/search" => {
            if rest.is_empty() {
                ParsedInput::InvalidCommand("Uso: /search <texto>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::Search {
                    query: rest.to_string(),
                })
            }
        }
        "/clipboard" | "/clip" => ParsedInput::Command(IrcCommand::ClipboardShare),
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
        assert_eq!(
            parse_chat_input("/poll \"¿Almorzamos?\" \"Pizza\" \"Tacos\""),
            ParsedInput::Command(IrcCommand::Poll {
                question: "¿Almorzamos?".to_string(),
                options: vec!["Pizza".to_string(), "Tacos".to_string()],
            })
        );
        assert!(matches!(
            parse_chat_input("/nick"),
            ParsedInput::InvalidCommand(_)
        ));
    }
}
