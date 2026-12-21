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
    Remote,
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
        name: "/remote",
        usage: "/remote",
        desc: "Abre asistencia remota de solo vista en chat privado",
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
        "/remote" | "/asistencia" => ParsedInput::Command(IrcCommand::Remote),
        "/help" => ParsedInput::Command(IrcCommand::Help),
        other => ParsedInput::InvalidCommand(format!(
            "Comando desconocido '{other}'. Usa /help para ver comandos."
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiSpec {
    pub emoji: &'static str,
    pub keywords: &'static str,
    /// 0 = Caras, 1 = Gestos, 2 = Símbolos, 3 = Objetos, 4 = Comida
    pub category: u8,
}

pub const EMOJI_CATALOG: &[EmojiSpec] = &[
    // 0: Caras
    EmojiSpec {
        emoji: "😀",
        keywords: "sonrisa feliz cara grin happy smile",
        category: 0,
    },
    EmojiSpec {
        emoji: "😃",
        keywords: "alegre sonrisa cara big smile happy",
        category: 0,
    },
    EmojiSpec {
        emoji: "😄",
        keywords: "risa feliz ojos grin smile joy",
        category: 0,
    },
    EmojiSpec {
        emoji: "😁",
        keywords: "dientes sonrisa feliz beam grin",
        category: 0,
    },
    EmojiSpec {
        emoji: "😂",
        keywords: "risa llorar carcajada laugh tears lol",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤣",
        keywords: "carcajada rodar risa rofl laugh",
        category: 0,
    },
    EmojiSpec {
        emoji: "😊",
        keywords: "sonrojo dulce feliz blush smile",
        category: 0,
    },
    EmojiSpec {
        emoji: "😇",
        keywords: "angel inocente santo halo angel",
        category: 0,
    },
    EmojiSpec {
        emoji: "🙂",
        keywords: "leve sonrisa bien slight smile",
        category: 0,
    },
    EmojiSpec {
        emoji: "😉",
        keywords: "guino broma complicidad wink",
        category: 0,
    },
    EmojiSpec {
        emoji: "😍",
        keywords: "amor corazones enamorado love eyes",
        category: 0,
    },
    EmojiSpec {
        emoji: "🥰",
        keywords: "carino corazones tierno love blush",
        category: 0,
    },
    EmojiSpec {
        emoji: "😘",
        keywords: "beso corazon kiss love",
        category: 0,
    },
    EmojiSpec {
        emoji: "😋",
        keywords: "rico delicioso sabroso yum tongue",
        category: 0,
    },
    EmojiSpec {
        emoji: "😜",
        keywords: "lengua guino loco playful wink",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤔",
        keywords: "pensar duda reflexion think hmm",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤨",
        keywords: "ceja duda sospecha raised eyebrow",
        category: 0,
    },
    EmojiSpec {
        emoji: "😐",
        keywords: "neutral serio poker neutral",
        category: 0,
    },
    EmojiSpec {
        emoji: "😑",
        keywords: "sin expresion cansado expressionless",
        category: 0,
    },
    EmojiSpec {
        emoji: "🙄",
        keywords: "ojos arriba fastidio eye roll",
        category: 0,
    },
    EmojiSpec {
        emoji: "😴",
        keywords: "dormir sueno zzz sleep tired",
        category: 0,
    },
    EmojiSpec {
        emoji: "😎",
        keywords: "gafas genial cool sunglasses",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤓",
        keywords: "lentes listo estudiar nerd geek",
        category: 0,
    },
    EmojiSpec {
        emoji: "🥳",
        keywords: "fiesta celebrar cumple party",
        category: 0,
    },
    EmojiSpec {
        emoji: "😮",
        keywords: "sorpresa boca abierta wow surprised",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤯",
        keywords: "mente explotada asombro mind blown",
        category: 0,
    },
    EmojiSpec {
        emoji: "😳",
        keywords: "sonrojado pena sorpresa flushed",
        category: 0,
    },
    EmojiSpec {
        emoji: "🥺",
        keywords: "ojitos por favor tierno pleading",
        category: 0,
    },
    EmojiSpec {
        emoji: "😢",
        keywords: "triste lagrima llorar sad cry",
        category: 0,
    },
    EmojiSpec {
        emoji: "😭",
        keywords: "llorar fuerte pena sob cry",
        category: 0,
    },
    EmojiSpec {
        emoji: "😤",
        keywords: "enojo bufido triunfo huff angry",
        category: 0,
    },
    EmojiSpec {
        emoji: "😡",
        keywords: "furia enojado rabia angry mad",
        category: 0,
    },
    EmojiSpec {
        emoji: "😱",
        keywords: "susto miedo grito scream fear",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤒",
        keywords: "enfermo fiebre termometro sick",
        category: 0,
    },
    EmojiSpec {
        emoji: "🤝",
        keywords: "trato acuerdo saludo handshake deal",
        category: 0,
    },
    EmojiSpec {
        emoji: "🫡",
        keywords: "saludo entendido orden salute",
        category: 0,
    },
    // 1: Gestos
    EmojiSpec {
        emoji: "👍",
        keywords: "bien ok like pulgar arriba thumbs up",
        category: 1,
    },
    EmojiSpec {
        emoji: "👎",
        keywords: "mal no pulgar abajo thumbs down",
        category: 1,
    },
    EmojiSpec {
        emoji: "👏",
        keywords: "aplauso bravo bien clap applause",
        category: 1,
    },
    EmojiSpec {
        emoji: "🙌",
        keywords: "celebrar genial manos arriba hooray",
        category: 1,
    },
    EmojiSpec {
        emoji: "🙏",
        keywords: "gracias por favor orar pray thanks",
        category: 1,
    },
    EmojiSpec {
        emoji: "👋",
        keywords: "hola adios saludo mano wave hello",
        category: 1,
    },
    EmojiSpec {
        emoji: "✌️",
        keywords: "paz victoria dos peace victory",
        category: 1,
    },
    EmojiSpec {
        emoji: "🤞",
        keywords: "suerte dedos cruzados luck fingers",
        category: 1,
    },
    EmojiSpec {
        emoji: "👌",
        keywords: "perfecto ok bien perfecto",
        category: 1,
    },
    EmojiSpec {
        emoji: "🤌",
        keywords: "chef beso gesto perfecto italian",
        category: 1,
    },
    EmojiSpec {
        emoji: "💪",
        keywords: "fuerza animo musculo strong flex",
        category: 1,
    },
    EmojiSpec {
        emoji: "🫶",
        keywords: "corazon manos carino heart hands",
        category: 1,
    },
    EmojiSpec {
        emoji: "👀",
        keywords: "ojos mirar atento eyes look",
        category: 1,
    },
    EmojiSpec {
        emoji: "☝️",
        keywords: "uno idea atento apuntar point up",
        category: 1,
    },
    EmojiSpec {
        emoji: "👉",
        keywords: "derecha mirar aqui point right",
        category: 1,
    },
    EmojiSpec {
        emoji: "👈",
        keywords: "izquierda atras point left",
        category: 1,
    },
    EmojiSpec {
        emoji: "🤷",
        keywords: "no se encoger hombros shrug",
        category: 1,
    },
    EmojiSpec {
        emoji: "🤦",
        keywords: "cara palma error facepalm",
        category: 1,
    },
    // 2: Símbolos
    EmojiSpec {
        emoji: "❤️",
        keywords: "corazon amor rojo heart love red",
        category: 2,
    },
    EmojiSpec {
        emoji: "🧡",
        keywords: "corazon naranja orange heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "💛",
        keywords: "corazon amarillo yellow heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "💚",
        keywords: "corazon verde green heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "💙",
        keywords: "corazon azul blue heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "💜",
        keywords: "corazon morado purple heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "🖤",
        keywords: "corazon negro black heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "💔",
        keywords: "corazon roto tristeza broken heart",
        category: 2,
    },
    EmojiSpec {
        emoji: "🔥",
        keywords: "fuego genial racha fire hot lit",
        category: 2,
    },
    EmojiSpec {
        emoji: "⭐",
        keywords: "estrella favorito star favorite",
        category: 2,
    },
    EmojiSpec {
        emoji: "✨",
        keywords: "brillos nuevo magia sparkles shine",
        category: 2,
    },
    EmojiSpec {
        emoji: "💯",
        keywords: "cien perfecto exacto hundred",
        category: 2,
    },
    EmojiSpec {
        emoji: "🎉",
        keywords: "fiesta confeti celebrar party",
        category: 2,
    },
    EmojiSpec {
        emoji: "🎊",
        keywords: "confeti celebracion fiesta",
        category: 2,
    },
    EmojiSpec {
        emoji: "✅",
        keywords: "listo hecho correcto check done ok",
        category: 2,
    },
    EmojiSpec {
        emoji: "❌",
        keywords: "error cancelar no cross wrong",
        category: 2,
    },
    EmojiSpec {
        emoji: "⚠️",
        keywords: "aviso alerta cuidado warning",
        category: 2,
    },
    EmojiSpec {
        emoji: "❓",
        keywords: "pregunta duda interrogacion question",
        category: 2,
    },
    EmojiSpec {
        emoji: "❗",
        keywords: "importante alerta exclamacion",
        category: 2,
    },
    EmojiSpec {
        emoji: "💡",
        keywords: "idea foco bombilla idea light",
        category: 2,
    },
    EmojiSpec {
        emoji: "⚡",
        keywords: "rayo rapido energia lightning fast",
        category: 2,
    },
    EmojiSpec {
        emoji: "💬",
        keywords: "mensaje chat hablar bubble",
        category: 2,
    },
    EmojiSpec {
        emoji: "🔔",
        keywords: "campana aviso notificacion bell",
        category: 2,
    },
    EmojiSpec {
        emoji: "🎵",
        keywords: "musica nota cancion music",
        category: 2,
    },
    // 3: Objetos
    EmojiSpec {
        emoji: "💻",
        keywords: "computadora pc portatil laptop work",
        category: 3,
    },
    EmojiSpec {
        emoji: "🖥️",
        keywords: "monitor pantalla escritorio desktop",
        category: 3,
    },
    EmojiSpec {
        emoji: "📱",
        keywords: "celular telefono movil phone",
        category: 3,
    },
    EmojiSpec {
        emoji: "⌨️",
        keywords: "teclado escribir keyboard",
        category: 3,
    },
    EmojiSpec {
        emoji: "🖱️",
        keywords: "raton mouse equipo",
        category: 3,
    },
    EmojiSpec {
        emoji: "🎧",
        keywords: "audifonos auriculares audio music",
        category: 3,
    },
    EmojiSpec {
        emoji: "🎤",
        keywords: "microfono voz grabar mic audio",
        category: 3,
    },
    EmojiSpec {
        emoji: "📷",
        keywords: "camara foto imagen camera photo",
        category: 3,
    },
    EmojiSpec {
        emoji: "📁",
        keywords: "carpeta archivos folder files",
        category: 3,
    },
    EmojiSpec {
        emoji: "📄",
        keywords: "documento archivo hoja file doc",
        category: 3,
    },
    EmojiSpec {
        emoji: "📌",
        keywords: "fijar chincheta pin note",
        category: 3,
    },
    EmojiSpec {
        emoji: "📎",
        keywords: "clip adjuntar attach paperclip",
        category: 3,
    },
    EmojiSpec {
        emoji: "🔒",
        keywords: "candado seguro privado lock",
        category: 3,
    },
    EmojiSpec {
        emoji: "🔑",
        keywords: "llave acceso clave key",
        category: 3,
    },
    EmojiSpec {
        emoji: "🛠️",
        keywords: "herramientas reparar ajustes tools",
        category: 3,
    },
    EmojiSpec {
        emoji: "⏰",
        keywords: "reloj alarma hora tiempo clock",
        category: 3,
    },
    EmojiSpec {
        emoji: "📅",
        keywords: "calendario fecha agenda calendar",
        category: 3,
    },
    EmojiSpec {
        emoji: "🚀",
        keywords: "cohete lanzar rapido rocket ship",
        category: 3,
    },
    EmojiSpec {
        emoji: "🏠",
        keywords: "casa hogar inicio home house",
        category: 3,
    },
    EmojiSpec {
        emoji: "🏆",
        keywords: "trofeo ganar premio trophy win",
        category: 3,
    },
    EmojiSpec {
        emoji: "🎁",
        keywords: "regalo sorpresa gift present",
        category: 3,
    },
    EmojiSpec {
        emoji: "🧩",
        keywords: "rompecabezas pieza modulo puzzle",
        category: 3,
    },
    // 4: Comida
    EmojiSpec {
        emoji: "☕",
        keywords: "cafe taza desayuno coffee mug",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍵",
        keywords: "te bebida caliente tea cup",
        category: 4,
    },
    EmojiSpec {
        emoji: "🥤",
        keywords: "refresco bebida vaso drink soda",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍺",
        keywords: "cerveza brindis bebida beer",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍕",
        keywords: "pizza comida rebanada food",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍔",
        keywords: "hamburguesa comida burger food",
        category: 4,
    },
    EmojiSpec {
        emoji: "🌮",
        keywords: "taco comida mexicana food",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍟",
        keywords: "papas fritas comida fries",
        category: 4,
    },
    EmojiSpec {
        emoji: "🥪",
        keywords: "sandwich bocadillo almuerzo lunch",
        category: 4,
    },
    EmojiSpec {
        emoji: "🥗",
        keywords: "ensalada comida sana salad",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍣",
        keywords: "sushi comida pescado food",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍰",
        keywords: "pastel tarta postre cake sweet",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍩",
        keywords: "dona rosquilla dulce donut",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍪",
        keywords: "galleta dulce snack cookie",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍎",
        keywords: "manzana fruta roja apple fruit",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍌",
        keywords: "banana platano fruta fruit",
        category: 4,
    },
    EmojiSpec {
        emoji: "🍓",
        keywords: "fresa fruta dulce strawberry",
        category: 4,
    },
    EmojiSpec {
        emoji: "🥑",
        keywords: "aguacate palta comida avocado",
        category: 4,
    },
];

pub fn filter_emojis(query: &str, category: Option<u8>) -> Vec<&'static EmojiSpec> {
    let q = query.trim().to_lowercase();
    if !q.is_empty() {
        return EMOJI_CATALOG
            .iter()
            .filter(|e| e.keywords.contains(&q) || e.emoji.contains(&q))
            .collect();
    }
    match category {
        Some(cat) => EMOJI_CATALOG.iter().filter(|e| e.category == cat).collect(),
        None => EMOJI_CATALOG.iter().collect(),
    }
}

/// Si el cursor está escribiendo una mención `@algo` al final del borrador,
/// devuelve `Some("algo")` (o `Some("")` si acaba de escribir `@`).
/// Evita dispararse dentro de correos como `usuario@dominio.com`.
pub fn extract_active_mention_query(text: &str) -> Option<String> {
    let at_idx = text.rfind('@')?;
    let before = &text[..at_idx];
    if let Some(prev) = before.chars().last()
        && (prev.is_alphanumeric() || prev == '_' || prev == '.')
    {
        return None;
    }
    let query = &text[at_idx + 1..];
    if query.chars().any(|c| c.is_whitespace() || c == '@') {
        return None;
    }
    if query.len() > 32 {
        return None;
    }
    Some(query.to_string())
}

/// Reemplaza el `@prefijo` activo al final del borrador por `@Apodo `.
pub fn complete_mention_in_draft(draft: &str, nickname: &str) -> String {
    if let Some(at_idx) = draft.rfind('@') {
        let before = &draft[..at_idx];
        let valid_boundary = before
            .chars()
            .last()
            .map(|c| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(true);
        if valid_boundary {
            return format!("{before}@{nickname} ");
        }
    }
    if draft.is_empty() || draft.ends_with(char::is_whitespace) {
        format!("{draft}@{nickname} ")
    } else {
        format!("{draft} @{nickname} ")
    }
}

/// Detecta si `body` menciona explícitamente `@own_nick` (sin distinguir
/// mayúsculas/minúsculas), respetando límites de palabra y evitando correos.
pub fn text_mentions_nick(body: &str, own_nick: &str) -> bool {
    let nick = own_nick.trim();
    if nick.is_empty() {
        return false;
    }
    let body_low = body.to_lowercase();
    let needle = format!("@{}", nick.to_lowercase());
    let mut start = 0;
    while let Some(rel) = body_low[start..].find(&needle) {
        let idx = start + rel;
        let valid_before = body_low[..idx]
            .chars()
            .last()
            .map(|c| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(true);
        let after_idx = idx + needle.len();
        let valid_after = body_low[after_idx..]
            .chars()
            .next()
            .map(|c| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(true);
        if valid_before && valid_after {
            return true;
        }
        start = after_idx;
    }
    false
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

    #[test]
    fn filters_emojis_by_es_and_en_keywords_and_category() {
        let risa = filter_emojis("risa", None);
        assert!(risa.iter().any(|e| e.emoji == "😂"));

        let coffee = filter_emojis("coffee", None);
        assert!(coffee.iter().any(|e| e.emoji == "☕"));

        let faces = filter_emojis("", Some(0));
        assert!(!faces.is_empty());
        assert!(faces.iter().all(|e| e.category == 0));
    }

    #[test]
    fn extracts_completes_and_detects_mentions_without_email_false_positives() {
        assert_eq!(extract_active_mention_query("@"), Some(String::new()));
        assert_eq!(
            extract_active_mention_query("Hola @an"),
            Some("an".to_string())
        );
        assert_eq!(extract_active_mention_query("hola mundo"), None);
        assert_eq!(extract_active_mention_query("correo@dominio.com"), None);
        assert_eq!(extract_active_mention_query("@ana hola"), None);

        assert_eq!(complete_mention_in_draft("Hola @an", "Ana"), "Hola @Ana ");
        assert_eq!(complete_mention_in_draft("@", "William"), "@William ");

        assert!(text_mentions_nick("Hola @William, revisa esto", "william"));
        assert!(text_mentions_nick("@Nodo2!", "Nodo2"));
        assert!(!text_mentions_nick("escribe a foo@Nodo2.local", "Nodo2"));
        assert!(!text_mentions_nick("Hola @Nodo20", "Nodo2"));
        assert!(!text_mentions_nick("Mensaje normal", "Nodo2"));
    }
}
