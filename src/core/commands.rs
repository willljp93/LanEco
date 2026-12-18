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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashCommandSpec {
    pub name: &'static str,
    pub usage: &'static str,
    pub desc: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandSpec] = &[
    SlashCommandSpec {
        name: "/help",
        usage: "/help",
        desc: "Muestra todos los comandos disponibles",
    },
    SlashCommandSpec {
        name: "/me",
        usage: "/me <acción>",
        desc: "Envía una acción en tercera persona",
    },
    SlashCommandSpec {
        name: "/msg",
        usage: "/msg <contacto> <texto>",
        desc: "Envía un mensaje privado directo",
    },
    SlashCommandSpec {
        name: "/join",
        usage: "/join <#grupo> [clave]",
        desc: "Crea o se une a un grupo de conversación",
    },
    SlashCommandSpec {
        name: "/leave",
        usage: "/leave [#grupo]",
        desc: "Sale del grupo actual o indicado",
    },
    SlashCommandSpec {
        name: "/nick",
        usage: "/nick <nombre>",
        desc: "Cambia tu nombre visible en la red",
    },
    SlashCommandSpec {
        name: "/topic",
        usage: "/topic <tema>",
        desc: "Cambia el tema visible del grupo actual",
    },
    SlashCommandSpec {
        name: "/mass",
        usage: "/mass <aviso>",
        desc: "Envía un aviso urgente a todos los contactos",
    },
    SlashCommandSpec {
        name: "/nudge",
        usage: "/nudge",
        desc: "Envía un zumbido de atención",
    },
    SlashCommandSpec {
        name: "/poll",
        usage: "/poll \"Pregunta\" \"Opción A\" \"Opción B\"",
        desc: "Crea una encuesta rápida en el chat",
    },
    SlashCommandSpec {
        name: "/dnd",
        usage: "/dnd [minutos]",
        desc: "Activa o desactiva No molestar",
    },
    SlashCommandSpec {
        name: "/call",
        usage: "/call",
        desc: "Inicia o finaliza una llamada de voz",
    },
    SlashCommandSpec {
        name: "/search",
        usage: "/search <texto>",
        desc: "Busca en todas las conversaciones",
    },
    SlashCommandSpec {
        name: "/clip",
        usage: "/clip",
        desc: "Comparte tu portapapeles con contactos de confianza",
    },
    SlashCommandSpec {
        name: "/whois",
        usage: "/whois <contacto>",
        desc: "Consulta dirección y confianza de un contacto",
    },
    SlashCommandSpec {
        name: "/connect",
        usage: "/connect <IP:Puerto>",
        desc: "Conecta directamente con un equipo remoto",
    },
    SlashCommandSpec {
        name: "/clear",
        usage: "/clear",
        desc: "Vacía el historial visible del chat actual",
    },
];

pub fn filter_slash_commands(input: &str) -> Vec<&'static SlashCommandSpec> {
    if !input.starts_with('/') || input.contains(char::is_whitespace) {
        return Vec::new();
    }
    let query = input.to_ascii_lowercase();
    SLASH_COMMANDS
        .iter()
        .filter(|spec| spec.name.starts_with(&query))
        .collect()
}

pub fn completion_text_for_usage(usage: &str) -> String {
    let trimmed = usage.trim();
    let stem = trimmed.split_whitespace().next().unwrap_or(trimmed);
    if trimmed.contains(char::is_whitespace) {
        format!("{stem} ")
    } else {
        stem.to_string()
    }
}

pub fn format_help_summary() -> String {
    let mut lines = vec!["Comandos disponibles:".to_string()];
    for spec in SLASH_COMMANDS {
        lines.push(format!("{} — {}", spec.usage, spec.desc));
    }
    lines.join("\n")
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
                ParsedInput::InvalidCommand("Uso: /msg <contacto> <mensaje>".to_string())
            } else {
                ParsedInput::Command(IrcCommand::PrivateMsg {
                    target: target.to_string(),
                    text: text.to_string(),
                })
            }
        }
        "/connect" => match rest.parse::<SocketAddr>() {
            Ok(addr) => ParsedInput::Command(IrcCommand::Connect { addr }),
            Err(_) => ParsedInput::InvalidCommand("Uso: /connect <IP:Puerto>".to_string()),
        },
        "/nick" => {
            if rest.is_empty() || rest.len() > 32 {
                ParsedInput::InvalidCommand(
                    "Uso: /nick <nuevo nombre> (1-32 caracteres)".to_string(),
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
                ParsedInput::InvalidCommand("Uso: /whois <contacto>".to_string())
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

    #[test]
    fn filters_slash_commands_and_builds_completion_text() {
        let all = filter_slash_commands("/");
        assert_eq!(all.len(), SLASH_COMMANDS.len());

        let n_cmds = filter_slash_commands("/n");
        let names: Vec<&str> = n_cmds.iter().map(|c| c.name).collect();
        assert_eq!(names, vec!["/nick", "/nudge"]);

        assert!(filter_slash_commands("/msg Ana hola").is_empty());
        assert!(filter_slash_commands("hola").is_empty());

        assert_eq!(
            completion_text_for_usage("/msg <contacto> <texto>"),
            "/msg "
        );
        assert_eq!(completion_text_for_usage("/nudge"), "/nudge");

        let help = format_help_summary();
        assert!(help.contains("/help"));
        assert!(!help.contains("PeerId"));
        assert!(!help.contains("SQLite"));
    }
}
