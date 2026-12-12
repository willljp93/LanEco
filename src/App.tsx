import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  Ban,
  BarChart2,
  Bell,
  Camera,
  Check,
  CheckCheck,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clipboard,
  Clock,
  Code2,
  Copy,
  Download,
  FileText,
  Folder,
  FolderOpen,
  Forward,
  Globe,
  Hash,
  Image as ImageIcon,
  Info,
  Link as LinkIcon,
  Lock,
  LogOut,
  Megaphone,
  MessageSquare,
  Mic,
  MoreVertical,
  Monitor,
  Palette,
  PanelLeft,
  PanelRight,
  Paperclip,
  Pencil,
  Phone,
  PhoneCall,
  PhoneOff,
  Pin,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Reply,
  Search,
  Send,
  Settings,
  ShieldAlert,
  ShieldCheck,
  Smile,
  Square,
  Sun,
  Moon,
  Trash2,
  Upload,
  User,
  Volume2,
  VolumeX,
  Wifi,
  WifiOff,
  X,
  ArrowLeftRight,
} from 'lucide-react';

type PresenceStatus = 'Disponible' | 'Ausente' | 'Ocupado' | 'Invisible';

interface PeerItem {
  peerId: string;
  nickname: string;
  addr: string;
  trust: 'Verificado (TOFU)' | 'Nuevo (sin fijar)';
  status: PresenceStatus;
  statusMessage: string;
  avatarUrl?: string;
}

interface PollData {
  id: string;
  question: string;
  options: string[];
  votes: Record<string, number[]>;
  allowMultiple: boolean;
}

interface ChatMessageItem {
  msgId: number;
  channel: string;
  privatePeerId?: string;
  senderId?: string;
  sender: string;
  senderAvatarUrl?: string;
  timestamp: string;
  text: string;
  replySender?: string;
  replyText?: string;
  linkUrl?: string;
  imageUrl?: string;
  audioUrl?: string;
  audioDuration?: string;
  audioTitle?: string;
  folderTitle?: string;
  folderCount?: number;
  fileTitle?: string;
  fileMeta?: string;
  savedPath?: string;
  isSystem: boolean;
  isOwn: boolean;
  isEdited?: boolean;
  isPinned?: boolean;
  isDeleted?: boolean;
  deliveryStatus?: 0 | 1 | 2; // 0 = en cola offline, 1 = enviado, 2 = entregado (ACK)
  reactions?: Record<string, string[]>;
  poll?: PollData;
}

interface DropzoneItem {
  itemId: string;
  ownerId: string;
  ownerNick: string;
  title: string;
  sizeText: string;
  shaHint: string;
  isOwn: boolean;
}

interface TransferItem {
  transferId: number;
  title: string;
  progressPercent: number;
  statusText: string;
  pendingDecision: boolean;
  isPaused: boolean;
  isActive: boolean;
  isFolder?: boolean;
  fileCount?: number;
  savedPath?: string;
}

interface ChatTabItem {
  id: string;
  title: string;
  kind: 'main' | 'channel' | 'private';
  unread: number;
  closable: boolean;
}

interface SettingsState {
  nickname: string;
  statusMessage: string;
  avatarUrl: string;
  languageIndex: number;
  launchStartup: boolean;
  startMinimized: boolean;
  closeToTray: boolean;
  checkFirewall: boolean;
  globalHotkey: string;
  pttHotkey: string;
  quicPort: string;
  discoveryPort: string;
  enableMdns: boolean;
  enableMulticast: boolean;
  multicastGroup: string;
  enableBroadcast: boolean;
  preferredNic: string;
  staticPeersCsv: string;
  peerTimeoutSecs: string;
  enableToast: boolean;
  respectDnd: boolean;
  dndScheduleEnabled: boolean;
  dndStartHour: string;
  dndEndHour: string;
  dndAutoFullscreen: boolean;
  dndAllowTrustedUrgent: boolean;
  allowMassPopups: boolean;
  muteAll: boolean;
  nudgeCooldownSecs: string;
  toastAppName: string;
  toastShowPreview: boolean;
  toastShowChannel: boolean;
  sndPublicEnabled: boolean;
  sndPublicWav: string;
  sndPrivateEnabled: boolean;
  sndPrivateWav: string;
  sndFileEnabled: boolean;
  sndFileWav: string;
  sndPresenceEnabled: boolean;
  sndPresenceWav: string;
  sndNudgeEnabled: boolean;
  sndNudgeWav: string;
  sndMassEnabled: boolean;
  sndMassWav: string;
  sndCallEnabled: boolean;
  sndCallWav: string;
  sndUiEnabled: boolean;
  sndUiWav: string;
  saveHistory: boolean;
  ephemeralMode: boolean;
  showDeletedPlaceholder: boolean;
  sendTyping: boolean;
  autoAwayMinutes: string;
  downloadDir: string;
  acceptPolicyIndex: number;
  autoAcceptMaxMb: string;
  bwLimitKbps: string;
  conflictPolicyIndex: number;
  enableSharedDropzone: boolean;
  enableSharedClipboard: boolean;
  dropzoneMaxMb: string;
  themeIndex: number; // 0 = Sistema, 1 = Claro, 2 = Oscuro
  fontSize: string;
  showTimestamps: boolean;
  shortTimestamps: boolean;
  layoutIndex: number; // 0 = Compacto, 1 = Burbujas, 2 = Tarjetas, 3 = IRC, 4 = WhatsApp, 5 = Telegram
  accentIndex: number; // 0 = Azul, 1 = Esmeralda, 2 = Violeta, 3 = Ámbar, 4 = Coral
  showAvatarsInChat: boolean;
  messageDensity: number; // 0 = Normal, 1 = Compacta, 2 = Amplia
  bubbleRadius: number; // 0 = Recto, 1 = Medio, 2 = Redondeado
  glassEffect: boolean;
  acrylicOpacity: number; // 40..100
  windowOpacity: number; // 55..100
  chatBgPreset: number; // 0=Auto, 1..4=Sólidos, 5..9=Degradados, 10=Personalizado
  chatBgCustom: string;
}

const CHAT_BG_PRESETS: Array<{
  id: number;
  label: string;
  kind: 'solid' | 'gradient';
  dark: string;
  light: string;
}> = [
  { id: 0, label: 'Auto', kind: 'solid', dark: '#18191D', light: '#F3F4F6' },
  { id: 1, label: 'Grafito', kind: 'solid', dark: '#18191D', light: '#F3F4F6' },
  { id: 2, label: 'Pizarra', kind: 'solid', dark: '#0F1117', light: '#E2E8F0' },
  { id: 3, label: 'Azul Noche', kind: 'solid', dark: '#0F172A', light: '#EFF6FF' },
  { id: 4, label: 'Bosque', kind: 'solid', dark: '#0D1F1A', light: '#F5F2EB' },
  {
    id: 5,
    label: 'Aurora',
    kind: 'gradient',
    dark: 'linear-gradient(135deg, #0F172A 0%, #1E1B4B 50%, #0F292E 100%)',
    light: 'linear-gradient(135deg, #E0F2FE 0%, #EDE9FE 52%, #DCFCE7 100%)',
  },
  {
    id: 6,
    label: 'Océano',
    kind: 'gradient',
    dark: 'linear-gradient(145deg, #091526 0%, #0F2B46 55%, #113C57 100%)',
    light: 'linear-gradient(145deg, #DBEAFE 0%, #E0F2FE 55%, #CCFBF1 100%)',
  },
  {
    id: 7,
    label: 'Atardecer',
    kind: 'gradient',
    dark: 'linear-gradient(140deg, #1E1320 0%, #2D192B 52%, #2B1F1B 100%)',
    light: 'linear-gradient(140deg, #FCE7F3 0%, #FFEDD5 55%, #FEF3C7 100%)',
  },
  {
    id: 8,
    label: 'Esmeralda',
    kind: 'gradient',
    dark: 'linear-gradient(140deg, #081C15 0%, #0F2922 52%, #132A2E 100%)',
    light: 'linear-gradient(140deg, #D1FAE5 0%, #ECFDF5 55%, #E0F2FE 100%)',
  },
  {
    id: 9,
    label: 'Medianoche',
    kind: 'gradient',
    dark: 'linear-gradient(145deg, #140E26 0%, #241744 52%, #18233C 100%)',
    light: 'linear-gradient(145deg, #EDE9FE 0%, #E0E7FF 55%, #F3E8FF 100%)',
  },
];

function makeAvatarDataUri(initials: string, bg: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" rx="32" fill="${bg}"/><text x="50%" y="54%" dominant-baseline="middle" text-anchor="middle" fill="#FFFFFF" font-family="Segoe UI, sans-serif" font-size="26" font-weight="700">${initials}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const INITIAL_PEERS: PeerItem[] = [
  {
    peerId: '9f4a21c8e301',
    nickname: 'William',
    addr: '192.168.1.42:45555',
    trust: 'Verificado (TOFU)',
    status: 'Disponible',
    statusMessage: 'En línea · LAN Gigabit',
    avatarUrl: makeAvatarDataUri('W', '#0EA5E9'),
  },
  {
    peerId: '3c8b77d019ab',
    nickname: 'Sofía_Diseño',
    addr: '192.168.1.58:45555',
    trust: 'Verificado (TOFU)',
    status: 'Ausente',
    statusMessage: 'Revisando mockups',
    avatarUrl: makeAvatarDataUri('S', '#8B5CF6'),
  },
  {
    peerId: 'a12e55f980cd',
    nickname: 'Carlos_Dev',
    addr: '10.147.20.14:45555',
    trust: 'Nuevo (sin fijar)',
    status: 'Ocupado',
    statusMessage: 'Compilando release',
    avatarUrl: makeAvatarDataUri('C', '#10B981'),
  },
];

const INITIAL_MESSAGES: ChatMessageItem[] = [
  {
    msgId: 0,
    channel: '#Main',
    sender: 'Sistema',
    timestamp: '17:50:12',
    text: 'Escuchando QUIC/TLS 1.3 en 0.0.0.0:45556',
    isSystem: true,
    isOwn: false,
  },
  {
    msgId: 1,
    channel: '#Main',
    senderId: '9f4a21c8e301',
    sender: 'William',
    timestamp: '17:51:04',
    text: 'Hola! Ya quedó listo el canal general P2P **sin servidores centrales**. Usa `Ctrl+K` para buscar en todo el historial.',
    isSystem: false,
    isOwn: false,
    isPinned: true,
    reactions: { '👍': ['Nodo2', 'Sofía_Diseño'], '🚀': ['Carlos_Dev'] },
  },
  {
    msgId: 2,
    channel: '#Main',
    sender: 'Nodo2',
    timestamp: '17:52:55',
    replySender: 'William',
    replyText: 'Hola! Ya quedó listo el canal general P2P sin servidores centrales.',
    text: 'Perfecto, recibiendo mensajes y transferencias por QUIC sin cortes:\n```rust\nlet tx = endpoint.connect(addr, "laneco.local").await?;\n```\nRevisa [la guía local](https://laneco.local/docs).',
    linkUrl: 'https://laneco.local/docs',
    isSystem: false,
    isOwn: true,
    deliveryStatus: 2,
  },
  {
    msgId: 5,
    channel: '#Main',
    senderId: '3c8b77d019ab',
    sender: 'Sofía_Diseño',
    timestamp: '17:53:10',
    text: '',
    isSystem: false,
    isOwn: false,
    poll: {
      id: 'poll-demo-1',
      question: '¿Probamos llamada P2P con Push-to-Talk después de compilar?',
      options: ['Sí, ahora mismo', 'En 15 minutos', 'Solo chat de texto'],
      votes: {
        William: [0],
        Sofía_Diseño: [0],
        Carlos_Dev: [1],
      },
      allowMultiple: false,
    },
  },
  {
    msgId: 0,
    channel: '#equipo',
    sender: 'Sistema',
    timestamp: '17:52:00',
    text: 'Te has unido al canal #equipo (cifrado local)',
    isSystem: true,
    isOwn: false,
  },
  {
    msgId: 3,
    channel: '#equipo',
    senderId: '9f4a21c8e301',
    sender: 'William',
    timestamp: '17:52:40',
    text: 'Probando la nueva interfaz Fluent responsiva con temas Claro y Oscuro.',
    isSystem: false,
    isOwn: false,
  },
  {
    msgId: 4,
    channel: '#equipo',
    sender: 'Nodo2',
    timestamp: '17:52:58',
    text: 'Ahora las burbujas, el área de escritura y las pestañas de configuración se adaptan al tamaño de la ventana.',
    isSystem: false,
    isOwn: true,
    deliveryStatus: 2,
  },
];

const INITIAL_DROPZONE: DropzoneItem[] = [
  {
    itemId: 'dz-1',
    ownerId: '9f4a21c8e301',
    ownerNick: 'William',
    title: 'Manual_Despliegue_LAN_v2.pdf',
    sizeText: '3.8 MB',
    shaHint: 'b8a1f4...91e0',
    isOwn: false,
  },
  {
    itemId: 'dz-2',
    ownerId: 'local',
    ownerNick: 'Nodo2',
    title: 'Plantilla_Config_ZeroTier.json',
    sizeText: '18 KB',
    shaHint: '4c29d0...7a11',
    isOwn: true,
  },
];

const QUICK_REACTIONS = ['👍', '❤️', '😂', '🎉', '🔥', '👀'];

const INITIAL_TRANSFERS: TransferItem[] = [
  {
    transferId: 1,
    title: 'laneco-win64-setup.msi',
    progressPercent: 68,
    statusText: 'Recibiendo de William · 14.2 MB/s',
    pendingDecision: false,
    isPaused: false,
    isActive: true,
    isFolder: false,
  },
  {
    transferId: 2,
    title: 'Fondos',
    progressPercent: 100,
    statusText: 'Carpeta completada (6 archivos) · Verificado con BLAKE3',
    pendingDecision: false,
    isPaused: false,
    isActive: false,
    isFolder: true,
    fileCount: 6,
    savedPath: 'C:\\Users\\Usuario\\Downloads\\LanEco\\Fondos',
  },
];

const STATUS_LABELS: PresenceStatus[] = ['Disponible', 'Ausente', 'Ocupado', 'Invisible'];
const EMOJI_CATEGORIES = [
  {
    icon: '😀',
    items: [
      '😀', '😃', '😄', '😁', '😅', '😂', '🤣', '😊',
      '😉', '😍', '🥰', '😘', '😎', '🤩', '🥳', '🤔',
      '😐', '😮', '😢', '😭', '😤', '😡', '🤯', '😴',
    ],
  },
  {
    icon: '👍',
    items: [
      '👍', '👎', '👏', '🙌', '🤝', '🙏', '💪', '✌️',
      '👌', '🤞', '🤟', '👋', '🤚', '🖐️', '☝️', '👇',
      '👀', '🗣️', '🫂', '🫡', '🫶', '💯', '✨', '🎉',
    ],
  },
  {
    icon: '🔥',
    items: [
      '🔥', '⚡', '🌟', '💥', '🌈', '☀️', '🌙', '❄️',
      '✅', '❌', '⚠️', '🚨', '🔒', '🔓', '🛡️', '🔔',
      '🚀', '🛸', '🏁', '🎯', '🏆', '🥇', '💎', '💡',
    ],
  },
  {
    icon: '💻',
    items: [
      '💻', '🖥️', '⌨️', '🖱️', '📱', '📡', '🔌', '🔋',
      '📁', '📂', '📄', '📎', '📌', '📝', '📦', '🗜️',
      '🔍', '🔧', '⚙️', '🧪', '📊', '📈', '🕒', '🌐',
    ],
  },
  {
    icon: '❤️',
    items: [
      '❤️', '🧡', '💛', '💚', '💙', '💜', '🖤', '🤍',
      '💬', '💭', '🗯️', '📢', '📣', '🎵', '🎶', '☕',
      '🍕', '🍔', '🍿', '🎂', '🍺', '🥤', '🍀', '🌟',
    ],
  },
];
const SETTINGS_TABS = [
  { title: 'General', icon: 'user' as const },
  { title: 'Red P2P', icon: 'wifi' as const },
  { title: 'Notificaciones y Sonidos', icon: 'bell' as const },
  { title: 'Privacidad y Seguridad', icon: 'shield' as const },
  { title: 'Transferencias y Apariencia', icon: 'palette' as const },
];

const ACCENT_PRESETS = [
  { name: 'Azul Fluent', dark: '#60CDFF', light: '#0067C0', darkSolid: '#0078D4', lightSolid: '#0067C0', darkFg: '#FFFFFF', lightFg: '#FFFFFF' },
  { name: 'Esmeralda', dark: '#34D399', light: '#059669', darkSolid: '#10B981', lightSolid: '#059669', darkFg: '#FFFFFF', lightFg: '#FFFFFF' },
  { name: 'Violeta', dark: '#A78BFA', light: '#7C3AED', darkSolid: '#8B5CF6', lightSolid: '#7C3AED', darkFg: '#FFFFFF', lightFg: '#FFFFFF' },
  { name: 'Ámbar', dark: '#FBBF24', light: '#D97706', darkSolid: '#D97706', lightSolid: '#B45309', darkFg: '#FFFFFF', lightFg: '#FFFFFF' },
  { name: 'Coral', dark: '#FB7185', light: '#E11D48', darkSolid: '#E11D48', lightSolid: '#BE123C', darkFg: '#FFFFFF', lightFg: '#FFFFFF' },
];

function statusColor(status: PresenceStatus): string {
  switch (status) {
    case 'Disponible':
      return '#22C55E';
    case 'Ausente':
      return '#F59E0B';
    case 'Ocupado':
      return '#EF4444';
    default:
      return '#71717A';
  }
}

export default function App() {
  const [windowSize, setWindowSize] = useState({
    width: typeof window !== 'undefined' ? window.innerWidth : 1180,
    height: typeof window !== 'undefined' ? window.innerHeight : 760,
  });

  useEffect(() => {
    const onResize = () =>
      setWindowSize({ width: window.innerWidth, height: window.innerHeight });
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, []);

  const [osDark, setOsDark] = useState<boolean>(() =>
    typeof window !== 'undefined'
      ? Boolean(window.matchMedia?.('(prefers-color-scheme: dark)').matches)
      : true,
  );

  const [reducedMotion, setReducedMotion] = useState<boolean>(() =>
    typeof window !== 'undefined'
      ? Boolean(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches)
      : false,
  );

  useEffect(() => {
    const mq = window.matchMedia?.('(prefers-color-scheme: dark)');
    if (!mq) return;
    const handler = (e: MediaQueryListEvent) => setOsDark(e.matches);
    mq.addEventListener('change', handler);
    return () => mq.removeEventListener('change', handler);
  }, []);

  useEffect(() => {
    const mq = window.matchMedia?.('(prefers-reduced-motion: reduce)');
    if (!mq) return;
    const handler = (e: MediaQueryListEvent) => setReducedMotion(e.matches);
    mq.addEventListener('change', handler);
    return () => mq.removeEventListener('change', handler);
  }, []);

  const [settings, setSettings] = useState<SettingsState>(() => {
    let savedAvatar = '';
    let savedStatusMsg = 'Listo en LAN';
    try {
      savedAvatar = localStorage.getItem('laneco_avatar_url') || '';
      const storedStatus = localStorage.getItem('laneco_status_message');
      if (storedStatus !== null) savedStatusMsg = storedStatus;
    } catch {
      // ignore storage access errors
    }
    return {
      nickname: 'Nodo2',
      statusMessage: savedStatusMsg,
      avatarUrl: savedAvatar,
      languageIndex: 0,
      launchStartup: false,
      startMinimized: false,
      closeToTray: true,
      checkFirewall: true,
      globalHotkey: 'Ctrl+Alt+L',
      pttHotkey: 'F9',
      quicPort: '45556',
      discoveryPort: '45554',
      enableMdns: true,
      enableMulticast: true,
      multicastGroup: '239.255.45.55',
      enableBroadcast: true,
      preferredNic: '',
      staticPeersCsv: '',
      peerTimeoutSecs: '45',
      enableToast: true,
      respectDnd: true,
      dndScheduleEnabled: false,
      dndStartHour: '22:00',
      dndEndHour: '08:00',
      dndAutoFullscreen: true,
      dndAllowTrustedUrgent: true,
      allowMassPopups: true,
      muteAll: false,
      nudgeCooldownSecs: '15',
      toastAppName: 'LanEco',
      toastShowPreview: true,
      toastShowChannel: true,
      sndPublicEnabled: true,
      sndPublicWav: '',
      sndPrivateEnabled: true,
      sndPrivateWav: '',
      sndFileEnabled: true,
      sndFileWav: '',
      sndPresenceEnabled: true,
      sndPresenceWav: '',
      sndNudgeEnabled: true,
      sndNudgeWav: '',
      sndMassEnabled: true,
      sndMassWav: '',
      sndCallEnabled: true,
      sndCallWav: '',
      sndUiEnabled: true,
      sndUiWav: '',
      saveHistory: true,
      ephemeralMode: false,
      showDeletedPlaceholder: true,
      sendTyping: true,
      autoAwayMinutes: '10',
      downloadDir: 'C:\\Users\\Usuario\\Downloads\\LanEco',
      acceptPolicyIndex: 0,
      autoAcceptMaxMb: '25',
      bwLimitKbps: '',
      conflictPolicyIndex: 0,
      enableSharedDropzone: true,
      enableSharedClipboard: true,
      dropzoneMaxMb: '250',
      themeIndex: 2, // Oscuro por defecto para coincidir con Windows Dark
      fontSize: '14',
      showTimestamps: true,
      shortTimestamps: false,
      layoutIndex: 1,
      accentIndex: 0,
      showAvatarsInChat: true,
      messageDensity: 0,
      bubbleRadius: 1,
      glassEffect: true,
      acrylicOpacity: 85,
      windowOpacity: 100,
      chatBgPreset: 0,
      chatBgCustom: '#1E293B',
    };
  });

  const [draftSettings, setDraftSettings] = useState<SettingsState>(settings);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState(0);

  const [statusIndex, setStatusIndex] = useState<number>(() => {
    try {
      const idx = Number(localStorage.getItem('laneco_status_index'));
      return Number.isFinite(idx) && idx >= 0 && idx < 4 ? idx : 0;
    } catch {
      return 0;
    }
  });
  const [statusMessage, setStatusMessage] = useState<string>(settings.statusMessage);
  const [channels, setChannels] = useState<string[]>(['#Main', '#equipo']);
  const [chatTabs, setChatTabs] = useState<ChatTabItem[]>([
    { id: '#Main', title: '#Main', kind: 'main', unread: 0, closable: false },
    { id: '#equipo', title: '#equipo', kind: 'channel', unread: 1, closable: true },
  ]);
  const [activeChannel, setActiveChannel] = useState('#Main');
  const [privateTargetId, setPrivateTargetId] = useState('');
  const [privateTargetNick, setPrivateTargetNick] = useState('');
  const [peers, setPeers] = useState<PeerItem[]>(INITIAL_PEERS);
  const [blockedPeers, setBlockedPeers] = useState<string[]>([]);
  const [selectedPeerId, setSelectedPeerId] = useState('');
  const [contextPeer, setContextPeer] = useState<{ id: string; nick: string; y: number } | null>(
    null,
  );
  const [userHidSidebar, setUserHidSidebar] = useState(false);
  const [sidebarForcedOpen, setSidebarForcedOpen] = useState(false);

  const [messages, setMessages] = useState<ChatMessageItem[]>(INITIAL_MESSAGES);
  const [transfers, setTransfers] = useState<TransferItem[]>(INITIAL_TRANSFERS);
  const [dropzoneItems, setDropzoneItems] = useState<DropzoneItem[]>(INITIAL_DROPZONE);
  const [sharedClipboard, setSharedClipboard] = useState<{ text: string; sender: string } | null>({
    text: 'quic://192.168.1.42:45555 · Token reunión LAN #Main',
    sender: 'William',
  });
  const [userHidDetails, setUserHidDetails] = useState(false);
  const [detailsForcedOpen, setDetailsForcedOpen] = useState(false);
  const [detailsTab, setDetailsTab] = useState<0 | 1 | 2>(0);

  const [showGlobalSearch, setShowGlobalSearch] = useState(false);
  const [globalSearchQuery, setGlobalSearchQuery] = useState('');
  const [showInChatSearch, setShowInChatSearch] = useState(false);
  const [inChatSearchQuery, setInChatSearchQuery] = useState('');
  const [inChatMatchPos, setInChatMatchPos] = useState(0);
  const [activeSearchMsgId, setActiveSearchMsgId] = useState<number | null>(null);
  const [showPollComposer, setShowPollComposer] = useState(false);
  const [pollQuestionDraft, setPollQuestionDraft] = useState('');
  const [pollOpt1Draft, setPollOpt1Draft] = useState('');
  const [pollOpt2Draft, setPollOpt2Draft] = useState('');
  const [pollOpt3Draft, setPollOpt3Draft] = useState('');
  const [pollAllowMultiDraft, setPollAllowMultiDraft] = useState(false);

  const [dndManualOverride, setDndManualOverride] = useState(false);
  const [offlinePeerIds, setOfflinePeerIds] = useState<string[]>([]);
  const [voiceCallState, setVoiceCallState] = useState<0 | 1 | 2 | 3>(0); // 0=Idle, 1=RingingOut, 2=RingingIn, 3=Active
  const [voiceCallPeerId, setVoiceCallPeerId] = useState('');
  const [voiceCallPeerNick, setVoiceCallPeerNick] = useState('');
  const [voiceCallSeconds, setVoiceCallSeconds] = useState(0);
  const [voiceCallMuted, setVoiceCallMuted] = useState(false);
  const [voiceCallPttMode, setVoiceCallPttMode] = useState(false);
  const [voiceCallPttHeld, setVoiceCallPttHeld] = useState(false);
  const [voicePeerSpeaking, setVoicePeerSpeaking] = useState(false);
  const [copiedCodeKey, setCopiedCodeKey] = useState('');

  const [showFirewallBanner, setShowFirewallBanner] = useState(false);
  const [massBanner, setMassBanner] = useState('');
  const [showMassCompose, setShowMassCompose] = useState(false);
  const [massDraft, setMassDraft] = useState('');
  const [showChannelJoin, setShowChannelJoin] = useState(false);
  const [joinChannelName, setJoinChannelName] = useState('#soporte');
  const [joinChannelPass, setJoinChannelPass] = useState('');

  const [replyTo, setReplyTo] = useState<{
    id: number;
    sender: string;
    preview: string;
  } | null>(null);
  const [editingMsg, setEditingMsg] = useState<{ id: number; original: string } | null>(null);
  const [selectedMsgIds, setSelectedMsgIds] = useState<number[]>([]);
  const [forwardItems, setForwardItems] = useState<ChatMessageItem[] | null>(null);
  const [contextMessage, setContextMessage] = useState<{
    msg: ChatMessageItem;
    x: number;
    y: number;
  } | null>(null);
  const [contextTransfer, setContextTransfer] = useState<{
    tr: TransferItem;
    x: number;
    y: number;
  } | null>(null);
  const [draftText, setDraftText] = useState('');
  const [showAttachMenu, setShowAttachMenu] = useState(false);
  const [showEmojiPicker, setShowEmojiPicker] = useState(false);
  const [emojiCategory, setEmojiCategory] = useState(0);
  const [typingHint, setTypingHint] = useState('');
  const [toastMsg, setToastMsg] = useState('');
  const [winToastPreview, setWinToastPreview] = useState<{
    appName: string;
    title: string;
    body: string;
  } | null>(null);
  const [hoverTooltip, setHoverTooltip] = useState<{
    text: string;
    rect: { left: number; top: number; width: number; height: number };
  } | null>(null);
  const [isShaking, setIsShaking] = useState(false);
  const [isRecordingVoice, setIsRecordingVoice] = useState(false);
  const [recordingSeconds, setRecordingSeconds] = useState(0);
  const [playingAudioMsgId, setPlayingAudioMsgId] = useState<number | null>(null);
  const [showScrollToBottom, setShowScrollToBottom] = useState(false);
  const [debugLogs, setDebugLogs] = useState<string[]>(() => [
    `[${new Date().toISOString()}] INFO LanEco UI preview iniciado (modo desarrollo)`,
  ]);
  const [showDebugLogModal, setShowDebugLogModal] = useState(false);

  const chatScrollRef = useRef<HTMLDivElement>(null);
  const chatBottomRef = useRef<HTMLDivElement>(null);
  const msgElementRefs = useRef<Record<number, HTMLDivElement | null>>({});
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const statusInputRef = useRef<HTMLInputElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const chatImageInputRef = useRef<HTMLInputElement>(null);
  const chatAudioInputRef = useRef<HTMLInputElement>(null);
  const activeAudioRef = useRef<HTMLAudioElement | null>(null);
  const voiceTimerRef = useRef<number | null>(null);
  const typingTimerRef = useRef<number | null>(null);
  const tabsNavRef = useRef<HTMLElement>(null);
  const [tabsScrollState, setTabsScrollState] = useState({
    canLeft: false,
    canRight: false,
    hasOverflow: false,
    thumbLeftPct: 0,
    thumbWidthPct: 100,
  });
  const nextMsgIdRef = useRef<number>(100);
  const audioCtxRef = useRef<AudioContext | null>(null);

  const appendDebugLog = (level: 'INFO' | 'WARN' | 'ERROR', message: string) => {
    const line = `[${new Date().toISOString()}] ${level} ${message}`;
    setDebugLogs((prev) => [...prev.slice(-199), line]);
  };

  useEffect(() => {
    const onWinError = (ev: ErrorEvent) => {
      appendDebugLog('ERROR', `${ev.message} (${ev.filename}:${ev.lineno})`);
    };
    const onRejection = (ev: PromiseRejectionEvent) => {
      appendDebugLog('ERROR', `Promise rechazada: ${String(ev.reason)}`);
    };
    window.addEventListener('error', onWinError);
    window.addEventListener('unhandledrejection', onRejection);
    return () => {
      window.removeEventListener('error', onWinError);
      window.removeEventListener('unhandledrejection', onRejection);
    };
  }, []);

  const isDark =
    settings.themeIndex === 2 ? true : settings.themeIndex === 1 ? false : osDark;
  const activeSettings = showSettings ? draftSettings : settings;
  const layoutStyle = activeSettings.layoutIndex;
  const fontPx = Math.max(10, Math.min(26, Number(activeSettings.fontSize) || 14));

  const effectiveShowSidebar =
    windowSize.width < 840 ? sidebarForcedOpen : !userHidSidebar;
  const effectiveShowDetails =
    windowSize.width < 960 ? detailsForcedOpen : !userHidDetails;
  const sidebarWidth = 264;
  const panelWidth = 304;
  const labelWidth = windowSize.width < 860 ? 160 : 216;

  const accentPreset = ACCENT_PRESETS[activeSettings.accentIndex] ?? ACCENT_PRESETS[0];

  const palette = useMemo(() => {
    const acrylicAlpha = Math.max(0.4, Math.min(0.98, (activeSettings.acrylicOpacity ?? 85) / 100));
    const surfaceAlpha = Math.max(0.38, acrylicAlpha - 0.04);
    const tipAlpha = Math.min(0.98, acrylicAlpha + 0.06);
    return isDark
      ? {
          bgBase: '#18191D',
          bgSidebar: '#121316',
          surfaceLow: '#1C1D22',
          bgSurface: '#22242A',
          bgSurfaceAlt: '#2A2C33',
          surfaceHigh: '#30333B',
          bgInput: '#191A1F',
          bgControl: '#2A2C33',
          bgHover: 'rgba(255,255,255,0.07)',
          bgSelected: `${accentPreset.dark}2E`,
          divider: 'rgba(255,255,255,0.08)',
          borderSubtle: 'rgba(255,255,255,0.10)',
          borderStrong: 'rgba(255,255,255,0.21)',
          textPrimary: '#F3F4F6',
          textSecondary: '#B5BAC5',
          textMuted: '#868D9B',
          accent: accentPreset.dark,
          accentSolid: accentPreset.darkSolid,
          accentFg: accentPreset.darkFg,
          ownBubbleBg: `${accentPreset.dark}2B`,
          ownBubbleBorder: `${accentPreset.dark}75`,
          warningBg: 'rgba(245, 158, 11, 0.17)',
          infoBg: `${accentPreset.dark}2B`,
          dangerBg: 'rgba(239, 68, 68, 0.18)',
          dangerFg: '#F87171',
          channelAccent: '#34D399',
          channelTint: 'rgba(16, 185, 129, 0.16)',
          privateAccent: '#C084FC',
          privateTint: 'rgba(168, 85, 247, 0.16)',
          waChatBg: '#0B141A',
          waOwnBg: '#005C4B',
          waOwnBorder: '#027A66',
          waOtherBg: '#202C33',
          waTick: '#53BDEB',
          tgChatBg: '#0E1621',
          tgOwnBg: '#2B5278',
          tgOwnBorder: '#3A6A98',
          tgOtherBg: '#182533',
          tgTick: '#64B5F6',
          glassBase: `rgba(30, 32, 38, ${acrylicAlpha.toFixed(2)})`,
          glassSurface: `rgba(38, 41, 50, ${surfaceAlpha.toFixed(2)})`,
          glassTooltipBg: `rgba(24, 26, 32, ${tipAlpha.toFixed(2)})`,
          glassBorder: 'rgba(255, 255, 255, 0.16)',
        }
      : {
          bgBase: '#F3F4F6',
          bgSidebar: '#EAECEF',
          surfaceLow: '#F8F9FB',
          bgSurface: '#FFFFFF',
          bgSurfaceAlt: '#F1F3F6',
          surfaceHigh: '#FFFFFF',
          bgInput: '#FFFFFF',
          bgControl: '#F8F9FB',
          bgHover: 'rgba(0,0,0,0.05)',
          bgSelected: `${accentPreset.light}21`,
          divider: 'rgba(0,0,0,0.09)',
          borderSubtle: 'rgba(0,0,0,0.10)',
          borderStrong: 'rgba(0,0,0,0.20)',
          textPrimary: '#111827',
          textSecondary: '#4B5563',
          textMuted: '#6B7280',
          accent: accentPreset.light,
          accentSolid: accentPreset.lightSolid,
          accentFg: accentPreset.lightFg,
          ownBubbleBg: `${accentPreset.light}1F`,
          ownBubbleBorder: `${accentPreset.light}61`,
          warningBg: 'rgba(245, 158, 11, 0.14)',
          infoBg: `${accentPreset.light}1F`,
          dangerBg: 'rgba(239, 68, 68, 0.13)',
          dangerFg: '#DC2626',
          channelAccent: '#059669',
          channelTint: 'rgba(16, 185, 129, 0.12)',
          privateAccent: '#9333EA',
          privateTint: 'rgba(168, 85, 247, 0.12)',
          waChatBg: '#EFEAE2',
          waOwnBg: '#D9FDD3',
          waOwnBorder: '#B8E7B0',
          waOtherBg: '#FFFFFF',
          waTick: '#0284C7',
          tgChatBg: '#E7EBF0',
          tgOwnBg: '#EFFDDE',
          tgOwnBorder: '#CBE9B4',
          tgOtherBg: '#FFFFFF',
          tgTick: '#3390EC',
          glassBase: `rgba(255, 255, 255, ${acrylicAlpha.toFixed(2)})`,
          glassSurface: `rgba(249, 250, 251, ${acrylicAlpha.toFixed(2)})`,
          glassTooltipBg: `rgba(255, 255, 255, ${tipAlpha.toFixed(2)})`,
          glassBorder: 'rgba(0, 0, 0, 0.14)',
        };
  }, [isDark, accentPreset, activeSettings.acrylicOpacity]);

  const visibleMessages = useMemo(() => {
    return privateTargetId
      ? messages.filter((m) => m.privatePeerId === privateTargetId)
      : messages.filter((m) => !m.privatePeerId && m.channel === activeChannel);
  }, [messages, activeChannel, privateTargetId]);

  const inChatMatchingIds = useMemo(() => {
    const q = inChatSearchQuery.trim().toLowerCase();
    if (!q) return [] as number[];
    return visibleMessages
      .filter(
        (m) =>
          m.text.toLowerCase().includes(q) ||
          m.sender.toLowerCase().includes(q) ||
          (m.fileTitle || '').toLowerCase().includes(q) ||
          (m.folderTitle || '').toLowerCase().includes(q) ||
          (m.poll?.question || '').toLowerCase().includes(q),
      )
      .map((m) => m.msgId);
  }, [visibleMessages, inChatSearchQuery]);

  const chatCanvasBg = useMemo(() => {
    const p = activeSettings.chatBgPreset;
    if (p === 10) {
      return /^#[0-9A-Fa-f]{6}$/.test(activeSettings.chatBgCustom.trim())
        ? activeSettings.chatBgCustom.trim()
        : isDark
          ? '#1E293B'
          : '#E2E8F0';
    }
    if (p > 0) {
      const preset = CHAT_BG_PRESETS.find((x) => x.id === p);
      if (preset) return isDark ? preset.dark : preset.light;
    }
    if (layoutStyle === 4) return palette.waChatBg;
    if (layoutStyle === 5) return palette.tgChatBg;
    return palette.bgBase;
  }, [activeSettings.chatBgPreset, activeSettings.chatBgCustom, isDark, layoutStyle, palette]);

  const hasCustomChatBg = activeSettings.chatBgPreset !== 0;

  const pinnedInScope = useMemo(() => {
    return visibleMessages.filter((m) => m.isPinned);
  }, [visibleMessages]);

  const queuedOutboxCount = useMemo(
    () => messages.filter((m) => m.isOwn && m.deliveryStatus === 0).length,
    [messages],
  );

  const globalSearchResults = useMemo(() => {
    const q = globalSearchQuery.trim().toLowerCase();
    const list = messages.filter((m) => !m.isSystem);
    if (!q) return list.slice(-14).reverse();
    return list
      .filter(
        (m) =>
          m.text.toLowerCase().includes(q) ||
          m.sender.toLowerCase().includes(q) ||
          (m.fileTitle || '').toLowerCase().includes(q) ||
          (m.folderTitle || '').toLowerCase().includes(q) ||
          (m.poll?.question || '').toLowerCase().includes(q),
      )
      .slice(-24)
      .reverse();
  }, [messages, globalSearchQuery]);

  const isDndActive = useMemo(() => {
    if (statusIndex === 2 || dndManualOverride) return true;
    if (!settings.dndScheduleEnabled) return false;
    const parseMins = (hhmm: string, fallback: number) => {
      const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim());
      if (!m) return fallback;
      return Number(m[1]) * 60 + Number(m[2]);
    };
    const now = new Date();
    const cur = now.getHours() * 60 + now.getMinutes();
    const start = parseMins(settings.dndStartHour, 22 * 60);
    const end = parseMins(settings.dndEndHour, 8 * 60);
    return start <= end ? cur >= start && cur < end : cur >= start || cur < end;
  }, [statusIndex, dndManualOverride, settings.dndScheduleEnabled, settings.dndStartHour, settings.dndEndHour]);

  const selectedPeer = useMemo(
    () => peers.find((p) => p.peerId === selectedPeerId) ?? null,
    [peers, selectedPeerId],
  );

  const jumpToMessageId = (targetId: number) => {
    setActiveSearchMsgId(targetId);
    const attemptScroll = () => {
      const node = msgElementRefs.current[targetId];
      if (node) {
        node.scrollIntoView({
          behavior: reducedMotion ? 'auto' : 'smooth',
          block: 'center',
        });
      }
    };
    window.requestAnimationFrame(attemptScroll);
    window.setTimeout(attemptScroll, 80);
  };

  useEffect(() => {
    if (inChatMatchingIds.length === 0) {
      setInChatMatchPos(0);
      if (!inChatSearchQuery.trim()) {
        setActiveSearchMsgId((curr) => (curr !== null ? null : curr));
      }
      return;
    }
    const nextIdx = inChatMatchingIds.length - 1;
    setInChatMatchPos(nextIdx);
    jumpToMessageId(inChatMatchingIds[nextIdx]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inChatSearchQuery, activeChannel, privateTargetId]);

  const stepInChatSearch = (delta: -1 | 1) => {
    if (inChatMatchingIds.length === 0) return;
    const next =
      (inChatMatchPos + delta + inChatMatchingIds.length) % inChatMatchingIds.length;
    setInChatMatchPos(next);
    jumpToMessageId(inChatMatchingIds[next]);
  };

  useEffect(() => {
    if (activeSearchMsgId !== null) return;
    setShowScrollToBottom(false);
    chatBottomRef.current?.scrollIntoView({ behavior: reducedMotion ? 'auto' : 'smooth' });
  }, [visibleMessages.length, activeChannel, privateTargetId, reducedMotion, activeSearchMsgId]);

  // Atajos de teclado globales (Ctrl+K, Ctrl+F, Escape, Push-to-Talk)
  useEffect(() => {
    const pttKey = (settings.pttHotkey || 'F9').trim().toUpperCase();
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setShowGlobalSearch((v) => !v);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        setShowInChatSearch((v) => !v);
        return;
      }
      if (e.key === 'Escape') {
        setShowGlobalSearch(false);
        setContextMessage(null);
        setContextPeer(null);
        setContextTransfer(null);
        setForwardItems(null);
        setSelectedMsgIds([]);
        return;
      }
      if (voiceCallState === 3 && voiceCallPttMode && e.key.toUpperCase() === pttKey) {
        setVoiceCallPttHeld(true);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (voiceCallState === 3 && voiceCallPttMode && e.key.toUpperCase() === pttKey) {
        setVoiceCallPttHeld(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
    };
  }, [settings.pttHotkey, voiceCallState, voiceCallPttMode]);

  const playWebSound = (kind: 'ui' | 'ring') => {
    if (settings.muteAll) return;
    if (kind === 'ui' && !settings.sndUiEnabled) return;
    if (kind === 'ring' && !settings.sndCallEnabled) return;
    try {
      const Ctx =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!Ctx) return;
      if (!audioCtxRef.current) {
        audioCtxRef.current = new Ctx();
      }
      const ctx = audioCtxRef.current;
      if (ctx.state === 'suspended') {
        ctx.resume().catch(() => {});
      }
      const now = ctx.currentTime;
      const playTone = (freq: number, startOffset: number, dur: number, vol: number) => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = 'sine';
        osc.frequency.setValueAtTime(freq, now + startOffset);
        gain.gain.setValueAtTime(0.0001, now + startOffset);
        gain.gain.linearRampToValueAtTime(vol, now + startOffset + 0.012);
        gain.gain.exponentialRampToValueAtTime(0.0001, now + startOffset + dur);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(now + startOffset);
        osc.stop(now + startOffset + dur + 0.02);
      };
      if (kind === 'ui') {
        playTone(760, 0, 0.055, 0.032);
      } else {
        playTone(660, 0, 0.22, 0.08);
        playTone(880, 0.25, 0.28, 0.08);
      }
    } catch {
      // ignore autoplay / audio context restrictions
    }
  };

  // Temporizador y simulación realista de llamada P2P
  useEffect(() => {
    if (voiceCallState === 0) {
      setVoiceCallSeconds(0);
      setVoicePeerSpeaking(false);
      return;
    }
    if (voiceCallState === 1) {
      const t = window.setTimeout(() => {
        setVoiceCallState(3);
        playWebSound('ui');
        showNotice(`Llamada P2P conectada con ${voiceCallPeerNick}.`);
      }, 1500);
      return () => window.clearTimeout(t);
    }
    if (voiceCallState === 2) {
      playWebSound('ring');
      const ringTimer = window.setInterval(() => {
        playWebSound('ring');
      }, 1900);
      return () => window.clearInterval(ringTimer);
    }
    if (voiceCallState === 3) {
      const interval = window.setInterval(() => {
        setVoiceCallSeconds((s) => s + 1);
        setVoicePeerSpeaking((prev) => (Math.random() > 0.55 ? !prev : prev));
      }, 1000);
      return () => window.clearInterval(interval);
    }
  }, [voiceCallState, voiceCallPeerNick, settings.muteAll, settings.sndCallEnabled]);

  useEffect(() => {
    return () => {
      if (voiceTimerRef.current) window.clearInterval(voiceTimerRef.current);
      if (typingTimerRef.current) window.clearTimeout(typingTimerRef.current);
      if (activeAudioRef.current) {
        activeAudioRef.current.pause();
        activeAudioRef.current = null;
      }
      if (audioCtxRef.current) {
        audioCtxRef.current.close().catch(() => {});
        audioCtxRef.current = null;
      }
    };
  }, []);

  const updateTabsScrollState = () => {
    const el = tabsNavRef.current;
    if (!el) return;
    const maxScroll = Math.max(0, el.scrollWidth - el.clientWidth);
    const hasOverflow = maxScroll > 2;
    const thumbWidthPct = hasOverflow
      ? Math.max(18, Math.round((el.clientWidth / el.scrollWidth) * 100))
      : 100;
    const thumbLeftPct = hasOverflow
      ? Math.round((el.scrollLeft / maxScroll) * (100 - thumbWidthPct))
      : 0;
    setTabsScrollState({
      canLeft: el.scrollLeft > 2,
      canRight: el.scrollLeft < maxScroll - 2,
      hasOverflow,
      thumbLeftPct,
      thumbWidthPct,
    });
  };

  useEffect(() => {
    const raf = window.requestAnimationFrame(updateTabsScrollState);
    return () => window.cancelAnimationFrame(raf);
  }, [chatTabs.length, windowSize.width, effectiveShowSidebar, effectiveShowDetails]);

  // Simular progreso de transferencia activa
  useEffect(() => {
    const timer = window.setInterval(() => {
      setTransfers((prev) =>
        prev.map((tr) => {
          if (!tr.isActive || tr.isPaused) return tr;
          if (tr.progressPercent >= 100) {
            return {
              ...tr,
              isActive: false,
              statusText: 'Completado · Verificado con BLAKE3',
            };
          }
          const next = Math.min(100, tr.progressPercent + 4);
          return {
            ...tr,
            progressPercent: next,
            statusText:
              next === 100
                ? 'Completado · Verificado con BLAKE3'
                : `Transfiriendo · ${next}%`,
            isActive: next < 100,
          };
        }),
      );
    }, 900);
    return () => window.clearInterval(timer);
  }, []);

  const showNotice = (msg: string) => {
    setToastMsg(msg);
    window.setTimeout(() => {
      setToastMsg((curr) => (curr === msg ? '' : curr));
    }, 2800);
  };

  const tipProps = (tooltip: string) => ({
    onMouseEnter: (e: React.MouseEvent<HTMLElement>) => {
      const r = e.currentTarget.getBoundingClientRect();
      setHoverTooltip({
        text: tooltip,
        rect: { left: r.left, top: r.top, width: r.width, height: r.height },
      });
    },
    onMouseLeave: () =>
      setHoverTooltip((curr) => (curr?.text === tooltip ? null : curr)),
  });

  const triggerWindowsToastPreview = (appName: string, title: string, body: string) => {
    const cleanName = appName.trim() || 'LanEco';
    setWinToastPreview({ appName: cleanName, title, body });
    window.setTimeout(() => {
      setWinToastPreview((curr) => (curr && curr.title === title ? null : curr));
    }, 3600);
  };

  const nowTime = () => {
    const d = new Date();
    return activeSettings.shortTimestamps ? d.toTimeString().slice(0, 5) : d.toTimeString().slice(0, 8);
  };

  const formatMmSs = (totalSecs: number) => {
    const mins = Math.floor(totalSecs / 60);
    const secs = totalSecs % 60;
    return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
  };

  const resolveSenderAvatar = (msg: ChatMessageItem): string => {
    if (msg.isOwn) return settings.avatarUrl || '';
    if (msg.senderAvatarUrl) return msg.senderAvatarUrl;
    const byId = msg.senderId ? peers.find((p) => p.peerId === msg.senderId) : undefined;
    if (byId?.avatarUrl) return byId.avatarUrl;
    const byNick = peers.find((p) => p.nickname === msg.sender);
    return byNick?.avatarUrl || '';
  };

  const pushMessage = (
    text: string,
    opts?: {
      isSystem?: boolean;
      isOwn?: boolean;
      sender?: string;
      senderId?: string;
      channel?: string;
      privatePeerId?: string;
      replySender?: string;
      replyText?: string;
      imageUrl?: string;
      linkUrl?: string;
      audioUrl?: string;
      audioDuration?: string;
      audioTitle?: string;
      folderTitle?: string;
      folderCount?: number;
      fileTitle?: string;
      fileMeta?: string;
      savedPath?: string;
      deliveryStatus?: 0 | 1 | 2;
      poll?: PollData;
    },
  ) => {
    const own = opts?.isOwn ?? !opts?.isSystem;
    const seq = nextMsgIdRef.current++;
    const msgId = opts?.isSystem ? 0 : Date.now() * 100 + (seq % 100);
    const targetPeer = opts?.privatePeerId ?? (privateTargetId || undefined);
    const initialStatus: 0 | 1 | 2 | undefined = own
      ? opts?.deliveryStatus ?? (targetPeer && offlinePeerIds.includes(targetPeer) ? 0 : 1)
      : undefined;

    setMessages((prev) => [
      ...prev,
      {
        msgId,
        channel: opts?.channel ?? activeChannel,
        privatePeerId: targetPeer,
        senderId: opts?.senderId,
        sender: opts?.sender ?? (opts?.isSystem ? 'Sistema' : settings.nickname),
        timestamp: activeSettings.showTimestamps ? nowTime() : '',
        text,
        replySender: opts?.replySender,
        replyText: opts?.replyText,
        linkUrl: opts?.linkUrl,
        imageUrl: opts?.imageUrl,
        audioUrl: opts?.audioUrl,
        audioDuration: opts?.audioDuration,
        audioTitle: opts?.audioTitle,
        folderTitle: opts?.folderTitle,
        folderCount: opts?.folderCount,
        fileTitle: opts?.fileTitle,
        fileMeta: opts?.fileMeta,
        savedPath: opts?.savedPath,
        isSystem: Boolean(opts?.isSystem),
        isOwn: own,
        deliveryStatus: initialStatus,
        poll: opts?.poll,
      },
    ]);

    if (!opts?.isSystem && !own) {
      if (typingTimerRef.current) {
        window.clearTimeout(typingTimerRef.current);
        typingTimerRef.current = null;
      }
      setTypingHint('');
    }

    if (own && initialStatus === 1 && msgId > 0) {
      window.setTimeout(() => {
        setMessages((prev) =>
          prev.map((m) => (m.msgId === msgId && m.deliveryStatus === 1 ? { ...m, deliveryStatus: 2 } : m)),
        );
      }, 360);
    }
  };

  const persistStatus = (nextIdx: number, nextMsg: string, announce = false) => {
    setStatusIndex(nextIdx);
    setStatusMessage(nextMsg);
    setSettings((prev) => ({ ...prev, statusMessage: nextMsg }));
    setDraftSettings((prev) => ({ ...prev, statusMessage: nextMsg }));
    try {
      localStorage.setItem('laneco_status_index', String(nextIdx));
      localStorage.setItem('laneco_status_message', nextMsg);
    } catch {
      // ignore storage access errors
    }
    if (announce) {
      statusInputRef.current?.blur();
      showNotice('Estado rápido guardado.');
    }
  };

  const handleAvatarFileSelected = (file: File) => {
    if (file.size > 2 * 1024 * 1024) {
      appendDebugLog('WARN', `Avatar rechazado por tamaño (${file.size} bytes)`);
      showNotice('La foto de perfil debe pesar máximo 2 MB.');
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = typeof reader.result === 'string' ? reader.result : '';
      if (!dataUrl) return;
      setSettings((prev) => ({ ...prev, avatarUrl: dataUrl }));
      setDraftSettings((prev) => ({ ...prev, avatarUrl: dataUrl }));
      try {
        localStorage.setItem('laneco_avatar_url', dataUrl);
      } catch {
        // ignore quota exceeded
      }
      showNotice('Foto de perfil guardada.');
    };
    reader.readAsDataURL(file);
  };

  const handleClearAvatar = () => {
    setSettings((prev) => ({ ...prev, avatarUrl: '' }));
    setDraftSettings((prev) => ({ ...prev, avatarUrl: '' }));
    try {
      localStorage.removeItem('laneco_avatar_url');
    } catch {
      // ignore
    }
    showNotice('Foto de perfil eliminada.');
  };

  const leaveChannel = (rawCh: string) => {
    const ch = rawCh.startsWith('#') ? rawCh : `#${rawCh}`;
    if (ch === '#Main') {
      showNotice('No puedes salir del canal general #Main.');
      return;
    }
    setChannels((prev) => prev.filter((c) => c !== ch));
    setChatTabs((prev) => prev.filter((t) => !(t.id === ch && t.kind === 'channel')));
    if (!privateTargetId && activeChannel === ch) {
      setActiveChannel('#Main');
    }
    showNotice(`Saliste del grupo ${ch}.`);
  };

  const handleSendInput = (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;

    if (editingMsg) {
      setMessages((prev) =>
        prev.map((m) =>
          m.msgId === editingMsg.id ? { ...m, text: trimmed, isEdited: true } : m,
        ),
      );
      setEditingMsg(null);
      showNotice('Mensaje editado.');
      return;
    }

    if (trimmed.startsWith('/')) {
      const [cmd, ...restParts] = trimmed.split(/\s+/);
      const rest = restParts.join(' ');
      if (cmd === '/clear') {
        setMessages((prev) =>
          prev.filter((m) =>
            privateTargetId
              ? m.privatePeerId !== privateTargetId
              : m.privatePeerId || m.channel !== activeChannel,
          ),
        );
        return;
      }
      if (cmd === '/help') {
        pushMessage(
          'Comandos disponibles:\n/me <acción> · /msg <par> <texto> · /join <#canal> [clave] · /leave [#canal]\n/poll Pregunta | Opción 1 | Opción 2 · /call <par> · /dnd [on|off] · /search <texto>\n/clip · /nick <nombre> · /mass <aviso> · /nudge · /clear',
          { isSystem: true },
        );
        return;
      }
      if (cmd === '/me' && rest) {
        pushMessage(`* ${settings.nickname} ${rest}`, { isSystem: false, isOwn: true });
        return;
      }
      if (cmd === '/nick' && rest) {
        setSettings((s) => ({ ...s, nickname: rest }));
        setDraftSettings((s) => ({ ...s, nickname: rest }));
        pushMessage(`Cambiaste tu nick a ${rest}`, { isSystem: true });
        return;
      }
      if (cmd === '/join' && rest) {
        handleJoinChannel(rest, '');
        return;
      }
      if (cmd === '/leave' || cmd === '/part') {
        leaveChannel(rest || activeChannel);
        return;
      }
      if (cmd === '/nudge') {
        triggerNudge();
        return;
      }
      if (cmd === '/mass' && rest) {
        setMassBanner(rest);
        pushMessage(`Aviso masivo enviado: ${rest}`, { isSystem: true });
        return;
      }
      if (cmd === '/dnd') {
        const arg = rest.trim().toLowerCase();
        const next = arg === 'on' ? true : arg === 'off' ? false : !dndManualOverride;
        setDndManualOverride(next);
        showNotice(next ? 'Modo No Molestar activado.' : 'Modo No Molestar desactivado.');
        return;
      }
      if (cmd === '/search') {
        setGlobalSearchQuery(rest);
        setShowGlobalSearch(true);
        return;
      }
      if (cmd === '/clip') {
        handleShareClipboard();
        return;
      }
      if (cmd === '/call') {
        const target =
          peers.find((p) => p.nickname.toLowerCase() === rest.trim().toLowerCase()) ||
          peers.find((p) => p.peerId === (privateTargetId || selectedPeerId)) ||
          peers[0];
        if (target) {
          startVoiceCall(target.peerId, target.nickname);
        } else {
          showNotice('No hay ningún contacto disponible para llamar.');
        }
        return;
      }
      if (cmd === '/poll' && rest) {
        const parts = rest.split('|').map((s) => s.trim()).filter(Boolean);
        if (parts.length >= 3) {
          handleCreatePoll(parts[0], parts[1], parts[2], parts[3] || '', false);
        } else {
          showNotice('Uso: /poll Pregunta | Opción 1 | Opción 2 [| Opción 3]');
        }
        return;
      }
    }

    pushMessage(trimmed, {
      isOwn: true,
      replySender: replyTo?.sender,
      replyText: replyTo?.preview,
    });
    playWebSound('ui');
    setReplyTo(null);
    if (typingTimerRef.current) {
      window.clearTimeout(typingTimerRef.current);
      typingTimerRef.current = null;
    }
    setTypingHint('');

    if (privateTargetId && offlinePeerIds.includes(privateTargetId)) {
      showNotice('Contacto desconectado: mensaje guardado en cola de envío diferido.');
      return;
    }

    if (!privateTargetId && peers.length > 0 && settings.sendTyping) {
      setTypingHint(`${peers[0].nickname} está escribiendo...`);
      typingTimerRef.current = window.setTimeout(() => {
        typingTimerRef.current = null;
        setTypingHint('');
      }, 1400);
    }
  };

  const handleToggleReaction = (msgId: number, emoji: string) => {
    playWebSound('ui');
    setMessages((prev) =>
      prev.map((m) => {
        if (m.msgId !== msgId || m.isDeleted) return m;
        const current: Record<string, string[]> = {};
        const alreadyHasSame = (m.reactions?.[emoji] ?? []).includes(settings.nickname);
        Object.entries(m.reactions ?? {}).forEach(([k, list]) => {
          const filtered = list.filter((u) => u !== settings.nickname);
          if (filtered.length > 0) current[k] = filtered;
        });
        if (!alreadyHasSame) {
          current[emoji] = [...(current[emoji] ?? []), settings.nickname];
        }
        return { ...m, reactions: current };
      }),
    );
  };

  const handleTogglePin = (msgId: number) => {
    playWebSound('ui');
    setMessages((prev) =>
      prev.map((m) => (m.msgId === msgId && !m.isDeleted ? { ...m, isPinned: !m.isPinned } : m)),
    );
  };

  const handleCreatePoll = (
    question: string,
    opt1: string,
    opt2: string,
    opt3: string,
    allowMultiple: boolean,
  ) => {
    const options = [opt1, opt2, opt3].map((o) => o.trim()).filter(Boolean);
    if (!question.trim() || options.length < 2) return;
    pushMessage('', {
      isOwn: true,
      poll: {
        id: `poll-${Date.now()}`,
        question: question.trim(),
        options,
        votes: {},
        allowMultiple,
      },
    });
  };

  const handleVotePoll = (msgId: number, optionIdx: number) => {
    setMessages((prev) =>
      prev.map((m) => {
        if (m.msgId !== msgId || !m.poll) return m;
        const votes = { ...m.poll.votes };
        const mine = votes[settings.nickname] ? [...votes[settings.nickname]] : [];
        if (m.poll.allowMultiple) {
          const pos = mine.indexOf(optionIdx);
          if (pos >= 0) mine.splice(pos, 1);
          else mine.push(optionIdx);
          votes[settings.nickname] = mine;
        } else {
          votes[settings.nickname] = mine.includes(optionIdx) ? [] : [optionIdx];
        }
        return { ...m, poll: { ...m.poll, votes } };
      }),
    );
  };

  const startVoiceCall = (peerId: string, peerNick: string) => {
    if (voiceCallState !== 0) {
      showNotice('Ya hay una llamada de voz activa o en curso.');
      return;
    }
    playWebSound('ui');
    setVoiceCallPeerId(peerId);
    setVoiceCallPeerNick(peerNick);
    setVoiceCallMuted(false);
    setVoiceCallPttHeld(false);
    setVoiceCallSeconds(0);
    setVoiceCallState(1);
    showNotice(`Iniciando llamada de voz P2P cifrada con ${peerNick}...`);
  };

  const acceptIncomingVoiceCall = () => {
    if (voiceCallState !== 2) return;
    playWebSound('ui');
    setVoiceCallSeconds(0);
    setVoiceCallState(3);
    showNotice(`Llamada conectada con ${voiceCallPeerNick}.`);
  };

  const hangupVoiceCall = () => {
    playWebSound('ui');
    const prevState = voiceCallState;
    const targetId = voiceCallPeerId;
    const targetNick = voiceCallPeerNick || 'Contacto';
    if (prevState === 2) {
      pushMessage(`Llamada de voz rechazada de ${targetNick}`, {
        isSystem: true,
        privatePeerId: targetId || undefined,
      });
    } else if (prevState === 1) {
      pushMessage(`Llamada cancelada a ${targetNick}`, {
        isSystem: true,
        privatePeerId: targetId || undefined,
      });
    }
    setVoiceCallState(0);
    setVoiceCallPeerId('');
    setVoiceCallPeerNick('');
    setVoiceCallSeconds(0);
    setVoiceCallPttHeld(false);
    setVoicePeerSpeaking(false);
    showNotice('Llamada P2P finalizada.');
  };

  const toggleSimulatedPeerOffline = (peerId: string) => {
    const isCurrentlyOffline = offlinePeerIds.includes(peerId);
    if (isCurrentlyOffline) {
      setOfflinePeerIds((prev) => prev.filter((id) => id !== peerId));
      let flushed = 0;
      setMessages((prev) =>
        prev.map((m) => {
          if (m.isOwn && m.privatePeerId === peerId && m.deliveryStatus === 0) {
            flushed += 1;
            return { ...m, deliveryStatus: 2 };
          }
          return m;
        }),
      );
      showNotice(
        flushed > 0
          ? `Par reconectado: ${flushed} mensaje(s) pendiente(s) entregados automáticamente.`
          : 'Par marcado nuevamente como conectado.',
      );
    } else {
      setOfflinePeerIds((prev) => [...prev, peerId]);
      showNotice('Par simulado como desconectado: los nuevos DM quedarán en cola offline.');
    }
  };

  const handleShareClipboard = async () => {
    if (!settings.enableSharedClipboard) {
      showNotice('Activa el portapapeles compartido en Configuración.');
      return;
    }
    let clip = '';
    try {
      clip = (await navigator.clipboard?.readText()) || '';
    } catch {
      clip = '';
    }
    const content = clip.trim() || `Enlace rápido LAN desde ${settings.nickname}: quic://192.168.1.15:${settings.quicPort}`;
    setSharedClipboard({ text: content, sender: `${settings.nickname} (tú)` });
    setDetailsTab(2);
    if (windowSize.width < 960) setDetailsForcedOpen(true);
    else setUserHidDetails(false);
    showNotice('Portapapeles compartido con pares verificados TOFU.');
  };

  const handleAddDropzoneItem = () => {
    if (!settings.enableSharedDropzone) {
      showNotice('El buzón compartido está desactivado en Configuración.');
      return;
    }
    const samples = [
      { title: 'Resumen_Arquitectura_P2P.pdf', sizeText: '4.1 MB' },
      { title: 'Captura_Diagnostico_QUIC.png', sizeText: '920 KB' },
      { title: 'Paquete_Assets_v3.zip', sizeText: '18.4 MB' },
    ];
    const pick = samples[dropzoneItems.length % samples.length];
    const id = `dz-${Date.now()}`;
    setDropzoneItems((prev) => [
      {
        itemId: id,
        ownerId: 'local',
        ownerNick: settings.nickname,
        title: pick.title,
        sizeText: pick.sizeText,
        shaHint: Math.random().toString(16).slice(2, 8),
        isOwn: true,
      },
      ...prev,
    ]);
    showNotice(`"${pick.title}" publicado en el buzón compartido de la LAN.`);
  };

  const handleCopyCodeBlock = (key: string, code: string) => {
    navigator.clipboard?.writeText(code).catch(() => {});
    setCopiedCodeKey(key);
    showNotice('Bloque de código copiado.');
    window.setTimeout(() => {
      setCopiedCodeKey((curr) => (curr === key ? '' : curr));
    }, 1500);
  };

  const renderInlineMarkdown = (line: string): React.ReactNode[] => {
    const tokenRe = /(\*\*[^*]+\*\*|\*[^*]+\*|`[^`]+`|\[[^\]]+\]\(https?:\/\/[^)]+\)|https?:\/\/[^\s]+)/g;
    const nodes: React.ReactNode[] = [];
    let lastIndex = 0;
    let match: RegExpExecArray | null;
    let k = 0;
    while ((match = tokenRe.exec(line)) !== null) {
      if (match.index > lastIndex) {
        nodes.push(line.slice(lastIndex, match.index));
      }
      const tok = match[0];
      if (tok.startsWith('**') && tok.endsWith('**')) {
        nodes.push(<strong key={`md-${k++}`}>{tok.slice(2, -2)}</strong>);
      } else if (tok.startsWith('*') && tok.endsWith('*')) {
        nodes.push(<em key={`md-${k++}`}>{tok.slice(1, -1)}</em>);
      } else if (tok.startsWith('`') && tok.endsWith('`')) {
        nodes.push(
          <code
            key={`md-${k++}`}
            className="px-1.5 py-0.5 rounded font-mono text-[0.88em]"
            style={{
              background: isDark ? 'rgba(0,0,0,0.34)' : 'rgba(0,0,0,0.07)',
              border: `1px solid ${palette.borderSubtle}`,
            }}
          >
            {tok.slice(1, -1)}
          </code>,
        );
      } else if (tok.startsWith('[')) {
        const lm = /^\[([^\]]+)\]\((https?:\/\/[^)]+)\)$/.exec(tok);
        if (lm) {
          nodes.push(
            <span
              key={`md-${k++}`}
              onClick={(e) => {
                e.stopPropagation();
                showNotice(`Enlace: ${lm[2]}`);
              }}
              className="underline font-semibold cursor-pointer"
              style={{ color: palette.accent }}
            >
              {lm[1]}
            </span>,
          );
        } else {
          nodes.push(tok);
        }
      } else {
        nodes.push(
          <span
            key={`md-${k++}`}
            onClick={(e) => {
              e.stopPropagation();
              showNotice(`Enlace: ${tok}`);
            }}
            className="underline cursor-pointer"
            style={{ color: palette.accent }}
          >
            {tok}
          </span>,
        );
      }
      lastIndex = tokenRe.lastIndex;
    }
    if (lastIndex < line.length) {
      nodes.push(line.slice(lastIndex));
    }
    return nodes;
  };

  const renderMarkdownContent = (msgKey: string, text: string) => {
    const parts: Array<{ type: 'text' | 'code'; lang?: string; content: string }> = [];
    const fenceRe = /```([a-zA-Z0-9_-]*)\n([\s\S]*?)```/g;
    let last = 0;
    let m: RegExpExecArray | null;
    while ((m = fenceRe.exec(text)) !== null) {
      if (m.index > last) {
        parts.push({ type: 'text', content: text.slice(last, m.index).replace(/\n+$/, '') });
      }
      parts.push({
        type: 'code',
        lang: m[1] || 'código',
        content: m[2].replace(/\n$/, ''),
      });
      last = fenceRe.lastIndex;
    }
    if (last < text.length) {
      parts.push({ type: 'text', content: text.slice(last).replace(/^\n+/, '') });
    }

    return (
      <div className="flex flex-col gap-1.5">
        {parts.map((part, pIdx) => {
          if (part.type === 'code') {
            const cKey = `${msgKey}-${pIdx}`;
            const copied = copiedCodeKey === cKey;
            return (
              <div
                key={cKey}
                className="rounded-lg overflow-hidden border"
                style={{
                  background: isDark ? '#111216' : '#F8FAFC',
                  borderColor: palette.borderSubtle,
                }}
              >
                <div
                  className="px-2.5 py-1 flex items-center justify-between gap-2 text-[10px] font-semibold"
                  style={{
                    background: isDark ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.04)',
                    borderBottom: `1px solid ${palette.borderSubtle}`,
                    color: palette.textMuted,
                  }}
                >
                  <span className="inline-flex items-center gap-1 uppercase tracking-wider">
                    <Code2 className="w-3 h-3" style={{ color: palette.accent }} />
                    {part.lang}
                  </span>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      handleCopyCodeBlock(cKey, part.content);
                    }}
                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer hover:opacity-80"
                    style={{ color: copied ? '#22C55E' : palette.accent }}
                  >
                    {copied ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                    <span>{copied ? 'Copiado' : 'Copiar'}</span>
                  </button>
                </div>
                <pre
                  className="p-2.5 text-xs font-mono whitespace-pre-wrap [overflow-wrap:anywhere] leading-relaxed"
                  style={{ color: palette.textPrimary }}
                >
                  <code>{part.content}</code>
                </pre>
              </div>
            );
          }
          if (!part.content) return null;
          return (
            <div
              key={`${msgKey}-t-${pIdx}`}
              className="whitespace-pre-wrap break-words [overflow-wrap:anywhere] min-w-0 leading-snug"
              style={{ fontSize: `${fontPx}px`, color: palette.textPrimary }}
            >
              {part.content.split('\n').map((line, lIdx, arr) => (
                <React.Fragment key={`${msgKey}-l-${pIdx}-${lIdx}`}>
                  {renderInlineMarkdown(line)}
                  {lIdx < arr.length - 1 && <br />}
                </React.Fragment>
              ))}
            </div>
          );
        })}
      </div>
    );
  };

  const toggleSelectMessage = (msgId: number) => {
    if (msgId <= 0) return;
    playWebSound('ui');
    setSelectedMsgIds((prev) =>
      prev.includes(msgId) ? prev.filter((id) => id !== msgId) : [...prev, msgId],
    );
  };

  const selectAllInScope = () => {
    const selectable = visibleMessages.filter((m) => !m.isSystem && m.msgId > 0).map((m) => m.msgId);
    playWebSound('ui');
    setSelectedMsgIds(selectable);
  };

  const clearSelection = () => {
    setSelectedMsgIds([]);
  };

  const formatMessageCopyText = (msg: ChatMessageItem): string => {
    if (msg.isDeleted) return '';
    return (
      msg.text ||
      msg.poll?.question ||
      msg.folderTitle ||
      msg.fileTitle ||
      msg.audioTitle ||
      msg.linkUrl ||
      ''
    );
  };

  const handleCopyMessage = (msg: ChatMessageItem) => {
    if (msg.isDeleted) return;
    const payload = formatMessageCopyText(msg);
    if (!payload) return;
    playWebSound('ui');
    navigator.clipboard?.writeText(payload).catch(() => {});
    showNotice('Mensaje copiado al portapapeles.');
  };

  const handleCopySelected = () => {
    const selectedSet = new Set(selectedMsgIds);
    const items = visibleMessages.filter((m) => selectedSet.has(m.msgId) && !m.isDeleted);
    const lines = items
      .map((m) => {
        const body = formatMessageCopyText(m) || (m.imageUrl ? '[Imagen]' : '');
        if (!body) return '';
        return items.length > 1 ? `[${m.timestamp}] ${m.sender}: ${body}` : body;
      })
      .filter(Boolean);
    if (lines.length === 0) return;
    playWebSound('ui');
    navigator.clipboard?.writeText(lines.join('\n')).catch(() => {});
    showNotice(
      lines.length === 1
        ? 'Mensaje copiado al portapapeles.'
        : `${lines.length} mensajes copiados al portapapeles.`,
    );
    clearSelection();
  };

  const toTombstoneMessage = (m: ChatMessageItem): ChatMessageItem => ({
    ...m,
    isDeleted: true,
    isEdited: false,
    isPinned: false,
    text: m.isOwn ? 'Eliminaste este mensaje' : 'Se eliminó este mensaje',
    imageUrl: undefined,
    audioUrl: undefined,
    audioDuration: undefined,
    audioTitle: undefined,
    fileTitle: undefined,
    fileMeta: undefined,
    folderTitle: undefined,
    folderCount: undefined,
    linkUrl: undefined,
    savedPath: undefined,
    replySender: undefined,
    replyText: undefined,
    reactions: undefined,
    poll: undefined,
  });

  const handleDeleteMessage = (msg: ChatMessageItem) => {
    playWebSound('ui');
    const keepTombstone = settings.showDeletedPlaceholder && !msg.isDeleted;
    if (keepTombstone) {
      setMessages((prev) => prev.map((m) => (m === msg ? toTombstoneMessage(m) : m)));
    } else {
      setMessages((prev) => prev.filter((m) => m !== msg));
    }
    setSelectedMsgIds((prev) => prev.filter((id) => id !== msg.msgId));
    if (editingMsg && editingMsg.id === msg.msgId) {
      setEditingMsg(null);
      setDraftText('');
    }
    showNotice(keepTombstone ? 'Mensaje eliminado (aviso conservado).' : 'Mensaje eliminado.');
  };

  const handleDeleteSelected = () => {
    if (selectedMsgIds.length === 0) return;
    playWebSound('ui');
    const selectedSet = new Set(selectedMsgIds);
    const keepTombstone = settings.showDeletedPlaceholder;
    setMessages((prev) => {
      const next: ChatMessageItem[] = [];
      for (const m of prev) {
        if (!selectedSet.has(m.msgId)) {
          next.push(m);
        } else if (keepTombstone && !m.isDeleted) {
          next.push(toTombstoneMessage(m));
        }
      }
      return next;
    });
    if (editingMsg && selectedSet.has(editingMsg.id)) {
      setEditingMsg(null);
      setDraftText('');
    }
    const count = selectedMsgIds.length;
    clearSelection();
    showNotice(`${count} mensaje(s) eliminado(s).`);
  };

  const handleOpenForwardSelected = () => {
    const selectedSet = new Set(selectedMsgIds);
    const items = visibleMessages.filter((m) => selectedSet.has(m.msgId) && !m.isDeleted);
    if (items.length === 0) {
      showNotice('Los mensajes eliminados no se pueden reenviar.');
      return;
    }
    playWebSound('ui');
    setForwardItems(items);
  };

  const sanitizeForwardText = (item: ChatMessageItem): string => {
    const raw = (item.text || '').trim();
    const hasAttachment = Boolean(
      item.imageUrl || item.audioUrl || item.audioTitle || item.fileTitle || item.folderTitle,
    );
    if (hasAttachment) {
      if (!raw) return '';
      const lower = raw.toLowerCase();
      if (
        lower === (item.fileTitle || '').toLowerCase() ||
        lower === (item.folderTitle || '').toLowerCase() ||
        lower === (item.audioTitle || '').toLowerCase() ||
        /^[a-z]:\\|^\\\\|^\//.test(raw) ||
        raw.startsWith('[Imagen') ||
        raw.startsWith('[Audio') ||
        raw.startsWith('[Archivo') ||
        raw.startsWith('[Carpeta')
      ) {
        return '';
      }
      return raw.startsWith('[Reenviado') ? raw : `[Reenviado de ${item.sender}] ${raw}`;
    }
    const base = raw || item.linkUrl || item.poll?.question || '';
    if (!base) return '';
    return base.startsWith('[Reenviado') ? base : `[Reenviado de ${item.sender}] ${base}`;
  };

  const handleForwardTo = (
    targetKind: 'main' | 'channel' | 'private',
    targetId: string,
    targetLabel: string,
  ) => {
    if (!forwardItems || forwardItems.length === 0) return;
    playWebSound('ui');
    if (targetKind === 'private') {
      ensureChatTab(targetId, targetLabel, 'private');
    }
    let forwardedCount = 0;
    for (const item of forwardItems) {
      if (item.isDeleted || item.isSystem) continue;
      const fwdText = sanitizeForwardText(item);
      pushMessage(fwdText, {
        isOwn: true,
        privatePeerId: targetKind === 'private' ? targetId : undefined,
        channel: targetKind === 'private' ? '#Main' : targetId,
        imageUrl: item.imageUrl,
        linkUrl: item.linkUrl,
        folderTitle: item.folderTitle,
        folderCount: item.folderCount,
        fileTitle: item.fileTitle,
        fileMeta: item.fileMeta,
        audioUrl: item.audioUrl,
        audioDuration: item.audioDuration,
        audioTitle: item.audioTitle,
        savedPath: item.savedPath,
      });
      forwardedCount += 1;
    }
    setForwardItems(null);
    clearSelection();
    showNotice(
      forwardedCount === 1
        ? `Mensaje reenviado a ${targetLabel}.`
        : `${forwardedCount} mensajes reenviados a ${targetLabel}.`,
    );
  };

  const triggerNudge = () => {
    playWebSound('ui');
    setIsShaking(true);
    window.setTimeout(() => setIsShaking(false), 450);
    pushMessage(`${settings.nickname} envió un zumbido a la sala.`, { isSystem: true });
  };

  const ensureChatTab = (id: string, title: string, kind: ChatTabItem['kind']) => {
    setChatTabs((prev) => {
      const idx = prev.findIndex((t) => t.id === id && t.kind === kind);
      if (idx >= 0) {
        return prev.map((t, i) =>
          i === idx ? { ...t, title, unread: 0 } : t,
        );
      }
      return [...prev, { id, title, kind, unread: 0, closable: kind !== 'main' }];
    });
  };

  const selectChatTab = (id: string, kind: ChatTabItem['kind']) => {
    clearSelection();
    setChatTabs((prev) =>
      prev.map((t) => (t.id === id && t.kind === kind ? { ...t, unread: 0 } : t)),
    );
    if (kind === 'private') {
      const tab = chatTabs.find((t) => t.id === id && t.kind === 'private');
      const peer = peers.find((p) => p.peerId === id);
      setPrivateTargetId(id);
      setPrivateTargetNick(peer?.nickname ?? tab?.title ?? id);
    } else {
      setPrivateTargetId('');
      setPrivateTargetNick('');
      setActiveChannel(id);
    }
  };

  const closeChatTab = (id: string, kind: ChatTabItem['kind']) => {
    if (kind === 'main' || id === '#Main') return;
    if (kind === 'channel') {
      leaveChannel(id);
      return;
    }
    const wasActive = privateTargetId === id;
    setChatTabs((prev) => prev.filter((t) => !(t.id === id && t.kind === kind)));
    if (wasActive) {
      selectChatTab('#Main', 'main');
    }
  };

  const openPrivateChat = (peerId: string, nickname: string) => {
    clearSelection();
    ensureChatTab(peerId, nickname, 'private');
    setPrivateTargetId(peerId);
    setPrivateTargetNick(nickname);
    if (windowSize.width < 840) {
      setSidebarForcedOpen(false);
    }
  };

  const clearCurrentChat = () => {
    setMessages((prev) =>
      prev.filter((m) =>
        privateTargetId
          ? m.privatePeerId !== privateTargetId
          : Boolean(m.privatePeerId) || m.channel !== activeChannel,
      ),
    );
    showNotice(
      privateTargetId
        ? `Conversación privada con ${privateTargetNick} limpiada.`
        : `Chat de ${activeChannel} limpiado.`,
    );
  };

  const handleJoinChannel = (rawName: string, pass: string) => {
    const clean = rawName.trim();
    if (!clean) return;
    clearSelection();
    const normalized = clean.startsWith('#') ? clean : `#${clean}`;
    if (!channels.includes(normalized)) {
      setChannels((prev) => [...prev, normalized]);
    }
    ensureChatTab(normalized, normalized, normalized === '#Main' ? 'main' : 'channel');
    setPrivateTargetId('');
    setPrivateTargetNick('');
    setActiveChannel(normalized);
    pushMessage(
      pass
        ? `Unido a ${normalized} con cifrado ChaCha20-Poly1305.`
        : `Unido al canal ${normalized}.`,
      { isSystem: true, channel: normalized, privatePeerId: undefined },
    );
  };

  const handlePinPeer = (peerId: string) => {
    setPeers((prev) =>
      prev.map((p) =>
        p.peerId === peerId ? { ...p, trust: 'Verificado (TOFU)' } : p,
      ),
    );
    showNotice('Huella Ed25519 fijada como Verificado (TOFU).');
  };

  const handleBlockPeer = (peerId: string) => {
    const found = peers.find((p) => p.peerId === peerId);
    setPeers((prev) => prev.filter((p) => p.peerId !== peerId));
    if (found) {
      setBlockedPeers((prev) => [...prev, `${found.nickname} (${peerId.slice(0, 6)})`]);
    }
    if (selectedPeerId === peerId) setSelectedPeerId('');
    if (privateTargetId === peerId) {
      setPrivateTargetId('');
      setPrivateTargetNick('');
    }
    showNotice('Contacto bloqueado.');
  };

  const openSimulatedPath = (label: string, path: string | undefined, isFolder: boolean) => {
    const targetPath = path || `${settings.downloadDir}\\${label}`;
    showNotice(
      isFolder
        ? `Abriendo carpeta: ${targetPath}`
        : `Abriendo archivo: ${targetPath}`,
    );
  };

  const revealSimulatedPath = (label: string, path?: string) => {
    const targetPath = path || `${settings.downloadDir}\\${label}`;
    showNotice(`Mostrando en Explorador: ${targetPath}`);
  };

  const simulateSendFile = (label: string, meta = '2.4 MB') => {
    const peer = privateTargetId
      ? peers.find((p) => p.peerId === privateTargetId)
      : null;
    const scopeLabel = peer ? peer.nickname : `${activeChannel} (todos los conectados)`;
    const id = Date.now() + Math.floor(Math.random() * 1000);
    const savedPath = `${settings.downloadDir}\\${label}`;
    setTransfers((prev) => [
      {
        transferId: id,
        title: label,
        progressPercent: 18,
        statusText: `Enviando a ${scopeLabel} · QUIC`,
        pendingDecision: false,
        isPaused: false,
        isActive: true,
        isFolder: false,
        savedPath,
      },
      ...prev,
    ]);
    pushMessage('', {
      isOwn: true,
      fileTitle: label,
      fileMeta: meta,
      savedPath,
    });
    playWebSound('ui');
  };

  const simulateSendFolder = (folderName: string, fileCount = 8) => {
    const peer = privateTargetId
      ? peers.find((p) => p.peerId === privateTargetId)
      : null;
    const scopeLabel = peer ? peer.nickname : `${activeChannel} (todos los conectados)`;
    const savedPath = `${settings.downloadDir}\\${folderName}`;
    setTransfers((prev) => [
      {
        transferId: Date.now() + Math.floor(Math.random() * 1000),
        title: folderName,
        progressPercent: 100,
        statusText: `Carpeta enviada a ${scopeLabel} (${fileCount} archivos · BLAKE3 OK)`,
        pendingDecision: false,
        isPaused: false,
        isActive: false,
        isFolder: true,
        fileCount,
        savedPath,
      },
      ...prev,
    ]);
    pushMessage('', {
      isOwn: true,
      folderTitle: folderName,
      folderCount: fileCount,
      savedPath,
    });
    playWebSound('ui');
    showNotice(`Carpeta "${folderName}" (${fileCount} archivos) enviada.`);
  };

  const handleSendAudioFiles = (files: FileList | null) => {
    if (!files || files.length === 0) return;
    playWebSound('ui');
    Array.from(files).forEach((file) => {
      const url = URL.createObjectURL(file);
      pushMessage('', {
        isOwn: true,
        audioUrl: url,
        audioTitle: file.name,
        audioDuration: '00:12',
        savedPath: `${settings.downloadDir}\\${file.name}`,
      });
    });
    showNotice('Audio enviado al chat.');
  };

  const startVoiceRecording = () => {
    if (isRecordingVoice) return;
    setShowAttachMenu(false);
    setShowEmojiPicker(false);
    setRecordingSeconds(0);
    setIsRecordingVoice(true);
    if (voiceTimerRef.current) window.clearInterval(voiceTimerRef.current);
    voiceTimerRef.current = window.setInterval(() => {
      setRecordingSeconds((s) => s + 1);
    }, 1000);
  };

  const cancelVoiceRecording = () => {
    if (voiceTimerRef.current) {
      window.clearInterval(voiceTimerRef.current);
      voiceTimerRef.current = null;
    }
    setIsRecordingVoice(false);
    setRecordingSeconds(0);
  };

  const stopAndSendVoiceRecording = () => {
    if (voiceTimerRef.current) {
      window.clearInterval(voiceTimerRef.current);
      voiceTimerRef.current = null;
    }
    const dur = formatMmSs(Math.max(1, recordingSeconds));
    setIsRecordingVoice(false);
    setRecordingSeconds(0);
    pushMessage('', {
      isOwn: true,
      audioTitle: 'Nota de voz',
      audioDuration: dur,
      savedPath: `${settings.downloadDir}\\nota_voz.wav`,
    });
    playWebSound('ui');
    showNotice(`Nota de voz (${dur}) enviada.`);
  };

  const toggleAudioPlay = (msg: ChatMessageItem) => {
    playWebSound('ui');
    if (playingAudioMsgId === msg.msgId) {
      activeAudioRef.current?.pause();
      activeAudioRef.current = null;
      setPlayingAudioMsgId(null);
      return;
    }
    activeAudioRef.current?.pause();
    if (msg.audioUrl) {
      const audio = new Audio(msg.audioUrl);
      activeAudioRef.current = audio;
      audio.onended = () => setPlayingAudioMsgId(null);
      audio.play().catch(() => {});
    }
    setPlayingAudioMsgId(msg.msgId);
    if (!msg.audioUrl) {
      window.setTimeout(() => {
        setPlayingAudioMsgId((curr) => (curr === msg.msgId ? null : curr));
      }, 2400);
    }
  };

  const handleSendChatImages = (files: FileList | null) => {
    if (!files || files.length === 0) return;
    playWebSound('ui');
    const targetPeer = privateTargetId
      ? peers.find((p) => p.peerId === privateTargetId)
      : null;
    const scopeLabel = targetPeer ? targetPeer.nickname : `${activeChannel} (todos los conectados)`;
    Array.from(files).forEach((file, idx) => {
      const reader = new FileReader();
      reader.onload = () => {
        const dataUrl = typeof reader.result === 'string' ? reader.result : '';
        if (!dataUrl) return;
        const savedPath = `${settings.downloadDir}\\${file.name}`;
        pushMessage('', { isOwn: true, imageUrl: dataUrl, savedPath });
        setTransfers((prev) => [
          {
            transferId: Date.now() + idx + Math.floor(Math.random() * 1000),
            title: file.name,
            progressPercent: 100,
            statusText: `Imagen enviada a ${scopeLabel} (BLAKE3 OK)`,
            pendingDecision: false,
            isPaused: false,
            isActive: false,
            isFolder: false,
            savedPath,
          },
          ...prev,
        ]);
      };
      reader.readAsDataURL(file);
    });
  };

  const trustedSummary = useMemo(() => {
    const list = peers.filter((p) => p.trust === 'Verificado (TOFU)').map((p) => p.nickname);
    return list.length ? list.join(', ') : 'Ninguno';
  }, [peers]);

  return (
    <div
      className="h-screen w-screen overflow-hidden flex flex-col select-none"
      style={{
        background: palette.bgBase,
        color: palette.textPrimary,
        fontFamily: '"Segoe UI Variable", "Segoe UI", system-ui, sans-serif',
        opacity: Math.max(0.55, Math.min(1, (activeSettings.windowOpacity ?? 100) / 100)),
      }}
    >
      {/* Barra superior del preview (simula marco nativo Windows 11 + selector rápido de tema) */}
      <div
        className="h-9 px-3 flex items-center justify-between shrink-0 text-xs"
        style={{
          background: palette.bgSidebar,
          borderBottom: `1px solid ${palette.borderSubtle}`,
        }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <img src="/icon.png" alt="LanEco" className="w-4 h-4 rounded-sm" />
          <span className="font-semibold truncate" style={{ color: palette.textPrimary }}>
            LanEco [nodo2] — {settings.nickname}:{settings.quicPort}
          </span>
          <span
            className="hidden sm:inline px-1.5 py-0.5 rounded text-[10px] font-medium"
            style={{
              background: palette.bgSurface,
              color: palette.textMuted,
              border: `1px solid ${palette.borderSubtle}`,
            }}
          >
            Preview Interactivo UI ({windowSize.width}×{windowSize.height}px)
          </span>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => {
              const nextTheme = isDark ? 1 : 2;
              setSettings((s) => ({ ...s, themeIndex: nextTheme }));
              setDraftSettings((s) => ({ ...s, themeIndex: nextTheme }));
            }}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded text-[11px] font-medium cursor-pointer transition"
            style={{
              background: palette.bgSurface,
              color: palette.textPrimary,
              border: `1px solid ${palette.borderSubtle}`,
            }}
            title="Alternar tema Claro / Oscuro"
          >
            {isDark ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
            <span>{isDark ? 'Tema Oscuro' : 'Tema Claro'}</span>
          </button>
          <button
            type="button"
            onClick={() => setShowFirewallBanner((v) => !v)}
            className="hidden md:inline-flex items-center gap-1 px-2 py-1 rounded text-[11px] cursor-pointer"
            style={{
              background: palette.bgSurface,
              color: palette.textSecondary,
              border: `1px solid ${palette.borderSubtle}`,
            }}
          >
            <ShieldCheck className="w-3.5 h-3.5" />
            <span>Banner Firewall</span>
          </button>
        </div>
      </div>

      {/* Toast flotante + Tooltip anclado arriba/abajo del botón + Preview notificación Windows */}
      {hoverTooltip &&
        (() => {
          const preferAbove =
            hoverTooltip.rect.top > windowSize.height * 0.52 ||
            hoverTooltip.rect.top + hoverTooltip.rect.height + 44 > windowSize.height;
          const centerX = hoverTooltip.rect.left + hoverTooltip.rect.width / 2;
          const clampedX = Math.max(120, Math.min(windowSize.width - 120, centerX));
          const topPos = Math.max(
            8,
            Math.min(
              windowSize.height - 38,
              preferAbove
                ? hoverTooltip.rect.top - 38
                : hoverTooltip.rect.top + hoverTooltip.rect.height + 8,
            ),
          );
          return (
            <div
              className="fixed -translate-x-1/2 z-50 px-2.5 py-1.5 rounded-md text-[11px] font-semibold shadow-lg pointer-events-none flex items-center gap-1.5 max-w-[calc(100vw-16px)] whitespace-nowrap"
              style={{
                left: `${clampedX}px`,
                top: `${topPos}px`,
                background: activeSettings.glassEffect ? palette.glassTooltipBg : palette.bgSurface,
                backdropFilter: activeSettings.glassEffect ? 'blur(14px)' : 'none',
                WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(14px)' : 'none',
                color: palette.textPrimary,
                border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
              }}
            >
              <Info className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
              <span className="truncate">{hoverTooltip.text}</span>
            </div>
          );
        })()}

      {toastMsg && (
        <div
          className="fixed bottom-4 right-4 z-50 px-3.5 py-2 rounded-lg text-xs font-medium shadow-lg"
          style={{
            background: activeSettings.glassEffect ? palette.glassTooltipBg : palette.bgSurface,
            backdropFilter: activeSettings.glassEffect ? 'blur(16px)' : 'none',
            WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(16px)' : 'none',
            color: palette.textPrimary,
            border: `1px solid ${palette.accent}`,
          }}
        >
          {toastMsg}
        </div>
      )}

      {winToastPreview && (
        <div
          className="fixed bottom-14 right-4 z-50 w-80 p-3 rounded-xl shadow-2xl flex flex-col gap-1.5"
          style={{
            background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
            backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
            WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
            color: palette.textPrimary,
            border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
          }}
        >
          <div className="flex items-center gap-2">
            <img src="/icon.png" alt="App" className="w-4 h-4 rounded-sm" />
            <span className="text-[11px] font-bold flex-1 truncate" style={{ color: palette.textSecondary }}>
              {winToastPreview.appName}
            </span>
            <span className="text-[10px]" style={{ color: palette.textMuted }}>
              Windows Toast
            </span>
            <button
              type="button"
              onClick={() => setWinToastPreview(null)}
              className="w-5 h-5 rounded flex items-center justify-center cursor-pointer"
              style={{ color: palette.textMuted }}
            >
              <X className="w-3 h-3" />
            </button>
          </div>
          <div className="text-xs font-bold truncate" style={{ color: palette.textPrimary }}>
            {winToastPreview.title}
          </div>
          <div className="text-[11px] leading-snug" style={{ color: palette.textSecondary }}>
            {winToastPreview.body}
          </div>
        </div>
      )}

      {/* CONTENIDO PRINCIPAL */}
      {!showSettings ? (
        <div
          className={`flex-1 min-h-0 overflow-hidden ${isShaking && !reducedMotion ? 'animate-pulse' : ''}`}
          style={{
            display: 'grid',
            gridTemplateColumns: `${effectiveShowSidebar ? sidebarWidth : 0}px minmax(0, 1fr) ${effectiveShowDetails ? panelWidth : 0}px`,
            transition: reducedMotion ? 'none' : 'grid-template-columns 0.18s cubic-bezier(0.2, 0.8, 0.2, 1)',
          }}
        >
          {/* 1) SIDEBAR IZQUIERDO (colapsable y auto-ocultable en ventanas estrechas) */}
          {effectiveShowSidebar && (
            <aside
              className="h-full shrink-0 flex flex-col overflow-hidden min-w-0"
              style={{
                width: `${sidebarWidth}px`,
                background: palette.bgSidebar,
                borderRight: `1px solid ${palette.divider}`,
              }}
            >
            <div className="p-3 flex flex-col gap-3 h-full min-h-0 min-w-0 overflow-hidden">
              {/* Marca + Settings */}
              <div
                className="px-2.5 py-2 rounded-xl flex items-center gap-2 min-w-0"
                style={{
                  background: palette.surfaceLow,
                  border: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <img src="/icon.png" alt="LanEco" className="w-6 h-6 rounded-md shrink-0" />
                <div className="min-w-0 flex-1">
                  <div
                    className="text-sm font-bold truncate leading-tight"
                    style={{ color: palette.textPrimary }}
                  >
                    LanEco
                  </div>
                  <div
                    className="text-[10px] truncate"
                    style={{ color: palette.textMuted }}
                  >
                    P2P · LAN cifrada
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    setDraftSettings(settings);
                    setShowSettings(true);
                  }}
                  className="w-8 h-8 rounded-lg flex items-center justify-center cursor-pointer transition-all duration-150 shrink-0"
                  style={{ color: palette.textPrimary, border: '1px solid transparent' }}
                  onMouseEnter={(e) => {
                    e.currentTarget.style.background = palette.bgHover;
                    e.currentTarget.style.borderColor = palette.borderStrong;
                    const r = e.currentTarget.getBoundingClientRect();
                    setHoverTooltip({
                      text: 'Abrir configuración',
                      rect: { left: r.left, top: r.top, width: r.width, height: r.height },
                    });
                  }}
                  onMouseLeave={(e) => {
                    e.currentTarget.style.background = 'transparent';
                    e.currentTarget.style.borderColor = 'transparent';
                    setHoverTooltip((curr) =>
                      curr?.text === 'Abrir configuración' ? null : curr,
                    );
                  }}
                >
                  <Settings className="w-4 h-4" />
                </button>
              </div>

              {/* Tarjeta de Perfil Propio */}
              <div
                className="p-2.5 rounded-xl flex flex-col gap-2 min-w-0 overflow-hidden"
                style={{
                  background: palette.bgSurface,
                  border: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="relative shrink-0">
                    <button
                      type="button"
                      onClick={() => fileInputRef.current?.click()}
                      {...tipProps('Clic para cambiar foto de perfil')}
                      className="group relative w-10 h-10 rounded-full flex items-center justify-center cursor-pointer overflow-hidden shadow-sm transition-transform hover:scale-105"
                      style={{ background: palette.accentSolid, color: palette.accentFg }}
                    >
                      {settings.avatarUrl ? (
                        <img src={settings.avatarUrl} alt="Avatar" className="w-full h-full object-cover" />
                      ) : (
                        <User className="w-5 h-5" />
                      )}
                      <span className="absolute inset-0 bg-black/45 opacity-0 group-hover:opacity-100 flex items-center justify-center transition">
                        <Camera className="w-3.5 h-3.5 text-white" />
                      </span>
                    </button>
                    <span
                      className="pointer-events-none absolute bottom-0 right-0 w-3 h-3 rounded-full"
                      style={{
                        background: statusColor(STATUS_LABELS[statusIndex]),
                        border: `2px solid ${palette.bgSurface}`,
                      }}
                    />
                    <input
                      type="file"
                      ref={fileInputRef}
                      className="hidden"
                      accept="image/*"
                      onChange={(e) => {
                        const file = e.target.files?.[0];
                        if (file) handleAvatarFileSelected(file);
                        e.currentTarget.value = '';
                      }}
                    />
                  </div>

                  <div className="min-w-0 flex-1 flex flex-col gap-1">
                    <div
                      className="text-sm font-bold truncate"
                      style={{ color: palette.textPrimary }}
                    >
                      {settings.nickname}
                    </div>
                    <select
                      value={statusIndex}
                      onChange={(e) => persistStatus(Number(e.target.value), statusMessage)}
                      className="w-full min-w-0 h-6.5 px-1.5 rounded-md text-xs outline-none cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      {STATUS_LABELS.map((label, idx) => (
                        <option key={label} value={idx}>
                          {label}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                <div className="flex items-center gap-1.5 min-w-0">
                  <input
                    ref={statusInputRef}
                    type="text"
                    value={statusMessage}
                    onChange={(e) => setStatusMessage(e.target.value)}
                    onBlur={() => {
                      if (statusMessage !== settings.statusMessage) {
                        persistStatus(statusIndex, statusMessage);
                      }
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        persistStatus(statusIndex, statusMessage, true);
                      }
                    }}
                    placeholder="Estado rápido..."
                    className="flex-1 min-w-0 h-7.5 px-2.5 rounded-lg text-xs outline-none"
                    style={{
                      background: palette.bgInput,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  />
                  <button
                    type="button"
                    onClick={() => persistStatus(statusIndex, statusMessage, true)}
                    {...tipProps('Guardar estado rápido')}
                    className="w-7.5 h-7.5 rounded-lg flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150"
                    style={{
                      background: palette.bgControl,
                      color: palette.accent,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <Check className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              {/* Canales */}
              <div className="flex flex-col gap-1 min-w-0">
                <div className="flex items-center justify-between px-1">
                  <span
                    className="text-[11px] font-bold tracking-wider"
                    style={{ color: palette.textMuted }}
                  >
                    CANALES
                  </span>
                  <button
                    type="button"
                    onClick={() => setShowChannelJoin((v) => !v)}
                    {...tipProps('Unirse o crear canal / grupo')}
                    className="w-6 h-6 rounded flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                    style={{ color: palette.textPrimary }}
                  >
                    <Plus className="w-3.5 h-3.5" />
                  </button>
                </div>

                <div className="max-h-36 overflow-y-auto flex flex-col gap-0.5 min-w-0">
                  {channels.map((ch) => {
                    const isActive = ch === activeChannel && !privateTargetId;
                    return (
                      <div
                        key={ch}
                        onClick={() => selectChatTab(ch, ch === '#Main' ? 'main' : 'channel')}
                        className="group h-8.5 px-2 rounded-md flex items-center gap-2 text-left cursor-pointer transition shrink-0 min-w-0"
                        style={{
                          background: isActive ? palette.bgSelected : 'transparent',
                          color: isActive ? palette.textPrimary : palette.textSecondary,
                        }}
                      >
                        {isActive && (
                          <span
                            className="w-[3px] h-4 rounded-full shrink-0"
                            style={{ background: palette.accent }}
                          />
                        )}
                        <Hash
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: isActive ? palette.accent : palette.textSecondary }}
                        />
                        <span
                          className={`text-[13px] truncate flex-1 min-w-0 ${isActive ? 'font-semibold' : 'font-medium'}`}
                        >
                          {ch.replace(/^#/, '')}
                        </span>
                        {ch !== '#Main' && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              leaveChannel(ch);
                            }}
                            {...tipProps(`Salir del grupo ${ch}`)}
                            className="w-6 h-6 rounded flex items-center justify-center opacity-60 group-hover:opacity-100 cursor-pointer transition-all duration-150 hover:scale-110 shrink-0"
                            style={{ color: palette.dangerFg }}
                          >
                            <LogOut className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>

                {privateTargetId && (
                  <div
                    className="h-8.5 px-2 rounded-md flex items-center gap-1.5 min-w-0"
                    style={{
                      background: palette.ownBubbleBg,
                      border: `1px solid ${palette.ownBubbleBorder}`,
                    }}
                  >
                    <MessageSquare className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
                    <span
                      className="text-xs font-semibold flex-1 truncate min-w-0"
                      style={{ color: palette.textPrimary }}
                    >
                      Privado · {privateTargetNick}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setPrivateTargetId('');
                        setPrivateTargetNick('');
                      }}
                      {...tipProps('Salir de chat privado')}
                      className="w-5 h-5 rounded flex items-center justify-center cursor-pointer transition-transform hover:scale-110 shrink-0"
                      style={{ color: palette.textPrimary }}
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                )}
              </div>

              {/* Usuarios en Red */}
              <div className="flex-1 min-h-0 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between px-1 gap-1">
                  <span
                    className="text-[11px] font-bold tracking-wider truncate flex-1"
                    style={{ color: palette.textMuted }}
                  >
                    USUARIOS EN RED ({peers.length})
                  </span>
                  <button
                    type="button"
                    onClick={() => setShowGlobalSearch(true)}
                    {...tipProps('Búsqueda global en historial y archivos (Ctrl+K)')}
                    className="w-6 h-6 rounded flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-110 shrink-0"
                    style={{ color: palette.textPrimary }}
                  >
                    <Search className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => showNotice('Descubrimiento mDNS / Multicast ejecutado.')}
                    {...tipProps('Buscar usuarios en la red LAN')}
                    className="w-6 h-6 rounded flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-110 shrink-0"
                    style={{ color: palette.textPrimary }}
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                </div>

                <div className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-1 pr-0.5">
                  {peers.length === 0 ? (
                    <div
                      className="p-3.5 rounded-xl text-center flex flex-col items-center gap-1.5"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <Wifi className="w-5 h-5" style={{ color: palette.textMuted }} />
                      <div
                        className="text-xs font-semibold"
                        style={{ color: palette.textSecondary }}
                      >
                        Buscando nodos en LAN...
                      </div>
                      <div className="text-[11px]" style={{ color: palette.textMuted }}>
                        mDNS / Multicast activo
                      </div>
                    </div>
                  ) : (
                    peers.map((peer) => {
                      const isSel = selectedPeerId === peer.peerId;
                      const isDm = privateTargetId === peer.peerId;
                      return (
                        <div
                          key={peer.peerId}
                          onClick={() => {
                            setSelectedPeerId(peer.peerId);
                            setDetailsTab(0);
                            if (windowSize.width < 960) {
                              setDetailsForcedOpen(true);
                            } else {
                              setUserHidDetails(false);
                            }
                            if (windowSize.width < 840) {
                              setSidebarForcedOpen(false);
                            }
                          }}
                          onDoubleClick={() => {
                            setSelectedPeerId(peer.peerId);
                            openPrivateChat(peer.peerId, peer.nickname);
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            setSelectedPeerId(peer.peerId);
                            setContextPeer({ id: peer.peerId, nick: peer.nickname, y: e.clientY });
                          }}
                          title="Doble clic para abrir chat privado 1 a 1"
                          className="group min-h-[54px] px-2 py-1.5 rounded-xl flex items-center gap-2 cursor-pointer transition shrink-0 min-w-0"
                          style={{
                            background: isDm
                              ? palette.ownBubbleBg
                              : isSel
                                ? palette.bgSelected
                                : 'transparent',
                            border:
                              isSel || isDm
                                ? `1px solid ${isDm ? palette.accent : palette.borderSubtle}`
                                : '1px solid transparent',
                          }}
                        >
                          <span
                            className="w-[3px] h-5 rounded-full shrink-0 transition-opacity"
                            style={{
                              background: isDm || isSel ? palette.accent : 'transparent',
                            }}
                          />
                          <div className="relative w-8.5 h-8.5 shrink-0">
                            <div
                              className="w-8.5 h-8.5 rounded-full flex items-center justify-center overflow-hidden"
                              style={{
                                background: isDm ? palette.accentSolid : palette.bgSurface,
                                border: `1px solid ${palette.borderStrong}`,
                                color: isDm ? palette.accentFg : palette.textSecondary,
                              }}
                            >
                              {peer.avatarUrl ? (
                                <img
                                  src={peer.avatarUrl}
                                  alt={peer.nickname}
                                  className="w-full h-full object-cover"
                                />
                              ) : (
                                <User className="w-4 h-4" />
                              )}
                            </div>
                            <span
                              className="absolute bottom-0 right-0 w-2.5 h-2.5 rounded-full"
                              style={{
                                background: statusColor(peer.status),
                                border: `2px solid ${palette.bgSidebar}`,
                              }}
                            />
                          </div>

                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1">
                              <span
                                className="text-[13px] font-semibold truncate flex-1"
                                style={{ color: palette.textPrimary }}
                              >
                                {peer.nickname}
                              </span>
                              {peer.trust === 'Verificado (TOFU)' && (
                                <ShieldCheck className="w-3.5 h-3.5 shrink-0 text-emerald-500" />
                              )}
                            </div>
                            <div
                              className="text-[11px] truncate"
                              style={{ color: palette.textSecondary }}
                            >
                              {peer.statusMessage || peer.status}
                            </div>
                          </div>

                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              setSelectedPeerId(peer.peerId);
                              setContextPeer({ id: peer.peerId, nick: peer.nickname, y: e.clientY });
                            }}
                            {...tipProps(`Acciones para ${peer.nickname}`)}
                            className="w-7 h-7 rounded-md flex items-center justify-center opacity-0 group-hover:opacity-100 cursor-pointer transition-all duration-150 shrink-0"
                            style={{ color: palette.textSecondary }}
                          >
                            <MoreVertical className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      );
                    })
                  )}
                </div>
              </div>
            </div>
            </aside>
          )}

          {/* 2) ÁREA CENTRAL DE CHAT */}
          <main
            className="relative min-w-0 h-full flex flex-col overflow-hidden"
            style={{ background: palette.bgBase }}
          >
            {/* Cabecera del Chat (desborda acciones a 2da fila en ventanas estrechas) */}
            <header
              className="min-h-14 px-3 py-1.5 flex flex-wrap items-center justify-between gap-2 shrink-0"
              style={{ borderBottom: `1px solid ${palette.divider}` }}
            >
              <div className="flex items-center gap-2 min-w-0 flex-1 basis-[210px]">
              <button
                type="button"
                onClick={() => {
                  if (windowSize.width < 840) {
                    setSidebarForcedOpen((v) => {
                      const next = !v;
                      if (next) setDetailsForcedOpen(false);
                      return next;
                    });
                  } else {
                    setUserHidSidebar((v) => !v);
                  }
                }}
                {...tipProps('Mostrar u ocultar barra lateral')}
                className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                style={{
                  background: effectiveShowSidebar ? palette.bgSelected : 'transparent',
                  color: effectiveShowSidebar ? palette.accent : palette.textPrimary,
                }}
              >
                <PanelLeft className="w-4 h-4" />
              </button>

              {(() => {
                const isPrivate = Boolean(privateTargetId);
                const isMain = !isPrivate && activeChannel === '#Main';
                const scopeColor = isPrivate
                  ? palette.privateAccent
                  : isMain
                    ? palette.accent
                    : palette.channelAccent;
                const scopeBg = isPrivate
                  ? palette.privateTint
                  : isMain
                    ? palette.infoBg
                    : palette.channelTint;
                const scopeLabel = isPrivate ? 'PRIVADO 1:1' : isMain ? 'GENERAL' : 'CANAL';
                return (
                  <>
                    <div
                      className="w-8 h-8 rounded-md flex items-center justify-center shrink-0"
                      style={{
                        background: scopeBg,
                        border: `1px solid ${scopeColor}`,
                        color: scopeColor,
                      }}
                    >
                      {isPrivate ? (
                        <Lock className="w-4 h-4" />
                      ) : isMain ? (
                        <Globe className="w-4 h-4" />
                      ) : (
                        <Hash className="w-4 h-4" />
                      )}
                    </div>

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 min-w-0">
                        <span
                          className="text-[15px] font-bold truncate"
                          style={{ color: palette.textPrimary }}
                        >
                          {isPrivate ? privateTargetNick : activeChannel}
                        </span>
                        <span
                          className="px-1.5 py-0.5 rounded text-[10px] font-bold shrink-0"
                          style={{
                            background: scopeBg,
                            color: scopeColor,
                            border: `1px solid ${scopeColor}`,
                          }}
                        >
                          {scopeLabel}
                        </span>
                      </div>
                      <div
                        className="text-[11px] truncate"
                        style={{ color: palette.textSecondary }}
                      >
                        {isPrivate
                          ? 'Conversación privada cifrada 1 a 1'
                          : 'Canal general P2P'}
                      </div>
                    </div>
                  </>
                );
              })()}
              </div>

              <div className="flex items-center justify-end flex-wrap gap-1 shrink-0 ml-auto">
                {(privateTargetId || selectedPeerId) && voiceCallState === 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      const pid = privateTargetId || selectedPeerId;
                      const p = peers.find((x) => x.peerId === pid);
                      if (p) startVoiceCall(p.peerId, p.nickname);
                    }}
                    {...tipProps('Iniciar llamada de voz P2P / Push-to-Talk')}
                    className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                    style={{ color: '#22C55E' }}
                  >
                    <Phone className="w-4 h-4" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => {
                    setShowInChatSearch((v) => {
                      if (v) {
                        setInChatSearchQuery('');
                        setActiveSearchMsgId(null);
                      }
                      return !v;
                    });
                  }}
                  {...tipProps('Buscar en este chat (Ctrl+F)')}
                  className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: showInChatSearch ? palette.bgSelected : 'transparent',
                    color: showInChatSearch ? palette.accent : palette.textPrimary,
                  }}
                >
                  <Search className="w-4 h-4" />
                </button>
                {!privateTargetId && activeChannel !== '#Main' && (
                  <button
                    type="button"
                    onClick={() => leaveChannel(activeChannel)}
                    {...tipProps(`Salir del grupo ${activeChannel}`)}
                    className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                    style={{ color: palette.dangerFg }}
                  >
                    <LogOut className="w-4 h-4" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={clearCurrentChat}
                  {...tipProps('Limpiar mensajes de este chat')}
                  className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{ color: palette.textPrimary }}
                >
                  <Trash2 className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={triggerNudge}
                  {...tipProps(
                    isDndActive
                      ? 'No Molestar inteligente activo · Clic para zumbido'
                      : 'Enviar zumbido de atención',
                  )}
                  className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: isDndActive ? palette.warningBg : 'transparent',
                    color: isDndActive ? '#F59E0B' : palette.textPrimary,
                  }}
                >
                  {isDndActive ? <Moon className="w-4 h-4" /> : <Bell className="w-4 h-4" />}
                </button>
                <button
                  type="button"
                  onClick={() => setShowMassCompose((v) => !v)}
                  {...tipProps('Enviar aviso masivo prioritario')}
                  className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: showMassCompose ? palette.bgSelected : 'transparent',
                    color: showMassCompose ? palette.accent : palette.textPrimary,
                  }}
                >
                  <Megaphone className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={() => setShowChannelJoin((v) => !v)}
                  {...tipProps('Unirse o crear canal / grupo')}
                  className="w-8 h-8 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: showChannelJoin ? palette.bgSelected : 'transparent',
                    color: showChannelJoin ? palette.accent : palette.textPrimary,
                  }}
                >
                  <Plus className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={() => {
                    if (windowSize.width < 960) {
                      setDetailsForcedOpen((v) => {
                        const next = !v;
                        if (next && windowSize.width < 840) setSidebarForcedOpen(false);
                        return next;
                      });
                    } else {
                      setUserHidDetails((v) => !v);
                    }
                  }}
                  {...tipProps('Mostrar u ocultar detalles y transferencias')}
                  className="h-8 px-2 rounded-lg flex items-center justify-center gap-1.5 cursor-pointer shrink-0 whitespace-nowrap transition-all duration-150"
                  style={{
                    background: effectiveShowDetails ? palette.bgSelected : 'transparent',
                    color: effectiveShowDetails ? palette.accent : palette.textPrimary,
                    border: effectiveShowDetails ? `1px solid ${palette.borderStrong}` : '1px solid transparent',
                  }}
                >
                  <PanelRight className="w-4 h-4 shrink-0" />
                  {transfers.length > 0 && (
                    <span
                      className="min-w-[18px] h-[18px] px-1.5 rounded-full text-[10px] font-bold inline-flex items-center justify-center leading-none whitespace-nowrap tabular-nums"
                      style={{ background: palette.accentSolid, color: palette.accentFg }}
                    >
                      {transfers.length}
                    </span>
                  )}
                </button>
              </div>
            </header>

            {/* Primary Tabs (Main / Canales / Privados) */}
            <div
              className="relative h-11 flex items-stretch shrink-0"
              style={{
                background: palette.surfaceLow,
                borderBottom: `1px solid ${palette.divider}`,
              }}
            >
              {tabsScrollState.canLeft && (
                <button
                  type="button"
                  onClick={() => {
                    tabsNavRef.current?.scrollBy({ left: -140, behavior: 'smooth' });
                  }}
                  title="Desplazar pestañas a la izquierda"
                  className="w-7 flex items-center justify-center shrink-0 cursor-pointer hover:opacity-90 z-10"
                  style={{
                    background: palette.surfaceLow,
                    color: palette.textPrimary,
                    borderRight: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <ChevronLeft className="w-4 h-4" />
                </button>
              )}
              <nav
                ref={tabsNavRef}
                onScroll={updateTabsScrollState}
                onWheel={(e) => {
                  const el = tabsNavRef.current;
                  if (!el) return;
                  const delta = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
                  if (delta !== 0 && el.scrollWidth > el.clientWidth) {
                    e.preventDefault();
                    el.scrollLeft += delta;
                    updateTabsScrollState();
                  }
                }}
                className="flex-1 min-w-0 px-3 flex items-stretch gap-1 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
              >
                {chatTabs.map((tab) => {
                  const active =
                    (tab.kind === 'private' && privateTargetId === tab.id) ||
                    (tab.kind !== 'private' && !privateTargetId && activeChannel === tab.id);
                  const accentColor =
                    tab.kind === 'private'
                      ? palette.privateAccent
                      : tab.kind === 'main'
                        ? palette.accent
                        : palette.channelAccent;
                  const tintBg =
                    tab.kind === 'private'
                      ? palette.privateTint
                      : tab.kind === 'main'
                        ? palette.infoBg
                        : palette.channelTint;
                  return (
                    <div
                      key={`${tab.kind}-${tab.id}`}
                      onClick={() => selectChatTab(tab.id, tab.kind)}
                      className="relative min-w-[112px] px-3 flex items-center justify-center gap-1.5 cursor-pointer shrink-0 transition"
                      style={{
                        background: active ? tintBg : 'transparent',
                        color: active ? palette.textPrimary : palette.textSecondary,
                      }}
                    >
                      {tab.kind === 'private' ? (
                        <Lock
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: active ? accentColor : palette.textSecondary }}
                        />
                      ) : tab.kind === 'main' ? (
                        <Globe
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: active ? accentColor : palette.textSecondary }}
                        />
                      ) : (
                        <Hash
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: active ? accentColor : palette.textSecondary }}
                        />
                      )}
                      <span className={`text-xs truncate ${active ? 'font-bold' : 'font-medium'}`}>
                        {tab.title}
                      </span>
                      {tab.unread > 0 && (
                        <span
                          className="min-w-[18px] h-4 px-1.5 rounded-full text-[10px] font-bold flex items-center justify-center"
                          style={{ background: accentColor, color: palette.accentFg }}
                        >
                          {tab.unread}
                        </span>
                      )}
                      {tab.closable && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            closeChatTab(tab.id, tab.kind);
                          }}
                          className="w-5 h-5 rounded-full flex items-center justify-center cursor-pointer hover:opacity-80"
                          style={{ color: palette.textMuted }}
                          title="Cerrar pestaña"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      )}
                      {active && (
                        <span
                          className="absolute bottom-0 left-2.5 right-2.5 h-[3px] rounded-t-full"
                          style={{ background: accentColor }}
                        />
                      )}
                    </div>
                  );
                })}
              </nav>
              {tabsScrollState.canRight && (
                <button
                  type="button"
                  onClick={() => {
                    tabsNavRef.current?.scrollBy({ left: 140, behavior: 'smooth' });
                  }}
                  title="Desplazar pestañas a la derecha"
                  className="w-7 flex items-center justify-center shrink-0 cursor-pointer hover:opacity-90 z-10"
                  style={{
                    background: palette.surfaceLow,
                    color: palette.textPrimary,
                    borderLeft: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <ChevronRight className="w-4 h-4" />
                </button>
              )}
              {tabsScrollState.hasOverflow && (
                <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px]">
                  <div
                    className="h-full rounded-full transition-all duration-100"
                    style={{
                      width: `${tabsScrollState.thumbWidthPct}%`,
                      marginLeft: `${tabsScrollState.thumbLeftPct}%`,
                      background: palette.borderStrong,
                    }}
                  />
                </div>
              )}
            </div>

            {/* Banners Contextuales */}
            {voiceCallState !== 0 && (
              <div
                className="px-4 py-2 flex flex-wrap items-center gap-2 text-xs"
                style={{
                  background: voiceCallState === 3 ? 'rgba(34, 197, 94, 0.14)' : palette.infoBg,
                  borderBottom: `1px solid ${voiceCallState === 3 ? '#22C55E' : palette.accent}`,
                }}
              >
                <PhoneCall
                  className={`w-4 h-4 shrink-0 ${voicePeerSpeaking ? 'animate-pulse' : ''}`}
                  style={{ color: voiceCallState === 3 ? '#22C55E' : palette.accent }}
                />
                <div className="min-w-0 flex-1 flex items-center gap-2">
                  <span className="font-bold truncate" style={{ color: palette.textPrimary }}>
                    {voiceCallPeerNick}
                  </span>
                  <span className="tabular-nums font-mono text-[11px]" style={{ color: palette.textSecondary }}>
                    {voiceCallState === 1
                      ? 'Llamando por QUIC...'
                      : voiceCallState === 2
                        ? 'Llamada entrante'
                        : `En llamada · ${formatMmSs(voiceCallSeconds)}`}
                  </span>
                  {voiceCallState === 3 && voicePeerSpeaking && (
                    <span className="text-[10px] font-semibold text-emerald-500">Hablando...</span>
                  )}
                </div>
                {voiceCallState === 3 && (
                  <>
                    <button
                      type="button"
                      onClick={() => setVoiceCallMuted((m) => !m)}
                      className="h-7 px-2.5 rounded text-[11px] font-semibold flex items-center gap-1 cursor-pointer"
                      style={{
                        background: voiceCallMuted ? palette.dangerBg : palette.bgControl,
                        color: voiceCallMuted ? palette.dangerFg : palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      {voiceCallMuted ? <VolumeX className="w-3.5 h-3.5" /> : <Mic className="w-3.5 h-3.5" />}
                      <span>{voiceCallMuted ? 'Silenciado' : 'Micrófono'}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setVoiceCallPttMode((m) => !m);
                        setVoiceCallPttHeld(false);
                      }}
                      className="h-7 px-2.5 rounded text-[11px] font-semibold flex items-center gap-1 cursor-pointer"
                      style={{
                        background: voiceCallPttMode ? palette.bgSelected : palette.bgControl,
                        color: voiceCallPttMode ? palette.accent : palette.textPrimary,
                        border: `1px solid ${voiceCallPttMode ? palette.accent : palette.borderSubtle}`,
                      }}
                    >
                      <Radio className="w-3.5 h-3.5" />
                      <span>{voiceCallPttMode ? 'PTT Activo' : 'Voz continua'}</span>
                    </button>
                    {voiceCallPttMode && (
                      <button
                        type="button"
                        onMouseDown={() => setVoiceCallPttHeld(true)}
                        onMouseUp={() => setVoiceCallPttHeld(false)}
                        onMouseLeave={() => setVoiceCallPttHeld(false)}
                        className="h-7 px-2.5 rounded text-[11px] font-bold cursor-pointer"
                        style={{
                          background: voiceCallPttHeld ? '#22C55E' : palette.accentSolid,
                          color: '#FFFFFF',
                        }}
                      >
                        {voiceCallPttHeld ? 'Transmitiendo...' : `Mantener (${settings.pttHotkey})`}
                      </button>
                    )}
                  </>
                )}
                <div className="flex items-center gap-2 shrink-0 py-0.5">
                  {voiceCallState === 2 && (
                    <button
                      type="button"
                      onClick={acceptIncomingVoiceCall}
                      className="h-7 px-3 rounded-md text-[11px] font-bold flex items-center gap-1.5 cursor-pointer shadow-xs"
                      style={{ background: '#16A34A', color: '#FFFFFF' }}
                    >
                      <PhoneCall className="w-3.5 h-3.5 shrink-0" />
                      <span>Aceptar</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={hangupVoiceCall}
                    className="h-7 px-3 rounded-md text-[11px] font-bold flex items-center gap-1.5 cursor-pointer shadow-xs"
                    style={{ background: '#DC2626', color: '#FFFFFF' }}
                  >
                    <PhoneOff className="w-3.5 h-3.5 shrink-0" />
                    <span>{voiceCallState === 2 ? 'Rechazar' : 'Colgar'}</span>
                  </button>
                </div>
              </div>
            )}

            {/* El buscador en chat ahora flota con desenfoque Acrylic dentro del lienzo del chat */}

            {pinnedInScope.length > 0 && (
              <div
                className="px-4 py-1.5 flex items-center gap-2 text-xs"
                style={{
                  background: palette.infoBg,
                  borderBottom: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <Pin className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
                <span className="font-bold shrink-0" style={{ color: palette.accent }}>
                  {pinnedInScope.length > 1 ? `Fijado (${pinnedInScope.length}):` : 'Fijado:'}
                </span>
                <span className="flex-1 truncate" style={{ color: palette.textPrimary }}>
                  {pinnedInScope[pinnedInScope.length - 1].text ||
                    pinnedInScope[pinnedInScope.length - 1].fileTitle ||
                    'Mensaje fijado'}
                </span>
                <button
                  type="button"
                  onClick={() => handleTogglePin(pinnedInScope[pinnedInScope.length - 1].msgId)}
                  {...tipProps('Desfijar mensaje destacado')}
                  className="p-1 cursor-pointer"
                  style={{ color: palette.textMuted }}
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}

            {queuedOutboxCount > 0 && (
              <div
                className="px-4 py-1.5 flex items-center gap-2 text-xs"
                style={{
                  background: palette.warningBg,
                  borderBottom: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <Clock className="w-3.5 h-3.5 shrink-0 text-amber-500" />
                <span className="flex-1 font-medium" style={{ color: palette.textPrimary }}>
                  {queuedOutboxCount} mensaje(s) privado(s) en cola offline — se entregarán automáticamente al reconectar.
                </span>
                {privateTargetId && offlinePeerIds.includes(privateTargetId) && (
                  <button
                    type="button"
                    onClick={() => toggleSimulatedPeerOffline(privateTargetId)}
                    className="h-6.5 px-2.5 rounded text-[11px] font-semibold cursor-pointer"
                    style={{ background: palette.accentSolid, color: palette.accentFg }}
                  >
                    Reconectar y entregar
                  </button>
                )}
              </div>
            )}

            {showPollComposer && (
              <div
                className="px-4 py-2.5 flex flex-col gap-2"
                style={{
                  background: palette.bgSurface,
                  borderBottom: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-xs font-bold" style={{ color: palette.textPrimary }}>
                    <BarChart2 className="w-4 h-4" style={{ color: palette.accent }} />
                    <span>Nueva encuesta en el chat</span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setShowPollComposer(false)}
                    className="p-1 cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
                <input
                  type="text"
                  value={pollQuestionDraft}
                  onChange={(e) => setPollQuestionDraft(e.target.value)}
                  placeholder="Pregunta de la encuesta..."
                  className="h-8 px-2.5 rounded text-xs outline-none"
                  style={{
                    background: palette.bgInput,
                    color: palette.textPrimary,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                />
                <div className="grid grid-cols-3 gap-2">
                  <input
                    type="text"
                    value={pollOpt1Draft}
                    onChange={(e) => setPollOpt1Draft(e.target.value)}
                    placeholder="Opción 1"
                    className="h-8 px-2.5 rounded text-xs outline-none"
                    style={{
                      background: palette.bgInput,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  />
                  <input
                    type="text"
                    value={pollOpt2Draft}
                    onChange={(e) => setPollOpt2Draft(e.target.value)}
                    placeholder="Opción 2"
                    className="h-8 px-2.5 rounded text-xs outline-none"
                    style={{
                      background: palette.bgInput,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  />
                  <input
                    type="text"
                    value={pollOpt3Draft}
                    onChange={(e) => setPollOpt3Draft(e.target.value)}
                    placeholder="Opción 3 (opc.)"
                    className="h-8 px-2.5 rounded text-xs outline-none"
                    style={{
                      background: palette.bgInput,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  />
                </div>
                <div className="flex items-center justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => setPollAllowMultiDraft((v) => !v)}
                    className="h-7 px-2.5 rounded text-[11px] font-semibold cursor-pointer"
                    style={{
                      background: pollAllowMultiDraft ? palette.bgSelected : palette.bgControl,
                      color: pollAllowMultiDraft ? palette.accent : palette.textSecondary,
                      border: `1px solid ${pollAllowMultiDraft ? palette.accent : palette.borderSubtle}`,
                    }}
                  >
                    {pollAllowMultiDraft ? '✓ Selección múltiple' : 'Opción única'}
                  </button>
                  <button
                    type="button"
                    disabled={!pollQuestionDraft.trim() || !pollOpt1Draft.trim() || !pollOpt2Draft.trim()}
                    onClick={() => {
                      handleCreatePoll(
                        pollQuestionDraft,
                        pollOpt1Draft,
                        pollOpt2Draft,
                        pollOpt3Draft,
                        pollAllowMultiDraft,
                      );
                      setPollQuestionDraft('');
                      setPollOpt1Draft('');
                      setPollOpt2Draft('');
                      setPollOpt3Draft('');
                      setPollAllowMultiDraft(false);
                      setShowPollComposer(false);
                    }}
                    className="h-7.5 px-3 rounded text-xs font-semibold cursor-pointer disabled:opacity-45"
                    style={{ background: palette.accentSolid, color: palette.accentFg }}
                  >
                    Publicar encuesta
                  </button>
                </div>
              </div>
            )}

            {showFirewallBanner && (
              <div
                className="px-4 py-2 flex items-center gap-2.5 text-xs"
                style={{
                  background: palette.warningBg,
                  borderBottom: '1px solid #F59E0B',
                }}
              >
                <ShieldCheck className="w-4 h-4 text-amber-500 shrink-0" />
                <span className="flex-1 font-semibold" style={{ color: palette.textPrimary }}>
                  Windows Defender Firewall: no se detectó regla de entrada para LanEco.
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setShowFirewallBanner(false);
                    showNotice('Regla de Firewall añadida correctamente.');
                  }}
                  className="px-2.5 py-1 rounded text-xs font-semibold cursor-pointer"
                  style={{ background: palette.accent, color: palette.accentFg }}
                >
                  Permitir acceso
                </button>
                <button
                  type="button"
                  onClick={() => setShowFirewallBanner(false)}
                  className="p-1 cursor-pointer"
                  style={{ color: palette.textPrimary }}
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}

            {massBanner && (
              <div
                className="px-4 py-2 flex items-center gap-2.5 text-xs"
                style={{
                  background: palette.infoBg,
                  borderBottom: `1px solid ${palette.accent}`,
                }}
              >
                <Megaphone className="w-4 h-4 shrink-0" style={{ color: palette.accent }} />
                <span className="flex-1 font-semibold" style={{ color: palette.textPrimary }}>
                  AVISO MASIVO: {massBanner}
                </span>
                <button
                  type="button"
                  onClick={() => setMassBanner('')}
                  className="p-1 cursor-pointer"
                  style={{ color: palette.textPrimary }}
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}

            {showMassCompose && (
              <div
                className="px-4 py-2.5 flex items-center gap-2"
                style={{
                  background: palette.bgSurface,
                  borderBottom: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <Megaphone className="w-4 h-4 shrink-0" style={{ color: palette.accent }} />
                <input
                  type="text"
                  value={massDraft}
                  onChange={(e) => setMassDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && massDraft.trim()) {
                      setMassBanner(massDraft.trim());
                      setMassDraft('');
                      setShowMassCompose(false);
                    }
                  }}
                  placeholder="Escribe un aviso prioritario para toda la red..."
                  className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                  style={{
                    background: palette.bgInput,
                    color: palette.textPrimary,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                />
                <button
                  type="button"
                  onClick={() => {
                    if (massDraft.trim()) {
                      setMassBanner(massDraft.trim());
                      setMassDraft('');
                      setShowMassCompose(false);
                    }
                  }}
                  className="h-8 px-3 rounded text-xs font-semibold cursor-pointer"
                  style={{ background: palette.accent, color: palette.accentFg }}
                >
                  Enviar aviso
                </button>
                <button
                  type="button"
                  onClick={() => setShowMassCompose(false)}
                  className="p-1.5 cursor-pointer"
                  style={{ color: palette.textPrimary }}
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
            )}

            {showChannelJoin && (
              <div
                className="px-4 py-2.5 flex flex-wrap items-center gap-2"
                style={{
                  background: palette.bgSurface,
                  borderBottom: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <Hash className="w-4 h-4 shrink-0" style={{ color: palette.accent }} />
                <input
                  type="text"
                  value={joinChannelName}
                  onChange={(e) => setJoinChannelName(e.target.value)}
                  placeholder="#canal"
                  className="w-32 h-8 px-2.5 rounded text-xs outline-none"
                  style={{
                    background: palette.bgInput,
                    color: palette.textPrimary,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                />
                <input
                  type="password"
                  value={joinChannelPass}
                  onChange={(e) => setJoinChannelPass(e.target.value)}
                  placeholder="Contraseña opcional (ChaCha20)"
                  className="flex-1 min-w-[160px] h-8 px-2.5 rounded text-xs outline-none"
                  style={{
                    background: palette.bgInput,
                    color: palette.textPrimary,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                />
                <button
                  type="button"
                  onClick={() => {
                    handleJoinChannel(joinChannelName, joinChannelPass);
                    setJoinChannelPass('');
                    setShowChannelJoin(false);
                  }}
                  className="h-8 px-3 rounded text-xs font-semibold cursor-pointer"
                  style={{ background: palette.accent, color: palette.accentFg }}
                >
                  Unirse
                </button>
                <button
                  type="button"
                  onClick={() => setShowChannelJoin(false)}
                  className="p-1.5 cursor-pointer"
                  style={{ color: palette.textPrimary }}
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
            )}

            {/* Historial de Mensajes (fondo configurable + Acrylic floating search + FAB desplazamiento) */}
            <div
              className="relative flex-1 min-h-0 flex flex-col overflow-hidden"
              style={{
                background: chatCanvasBg,
              }}
            >
              {showInChatSearch && (
                <div className="absolute top-2.5 left-3 right-3 z-20 pointer-events-auto">
                  <div
                    className="px-3 py-2 rounded-xl flex flex-wrap items-center gap-1.5 text-xs shadow-xl"
                    style={{
                      background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
                      backdropFilter: activeSettings.glassEffect ? 'blur(20px)' : 'none',
                      WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(20px)' : 'none',
                      border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                    }}
                  >
                    <Search className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
                    <input
                      type="text"
                      autoFocus
                      value={inChatSearchQuery}
                      onChange={(e) => setInChatSearchQuery(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          stepInChatSearch(e.shiftKey ? -1 : 1);
                        } else if (e.key === 'Escape') {
                          setShowInChatSearch(false);
                          setInChatSearchQuery('');
                          setActiveSearchMsgId(null);
                        }
                      }}
                      placeholder="Buscar en esta conversación..."
                      className="flex-1 min-w-[120px] h-7.5 px-2.5 rounded-md text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                    {inChatSearchQuery && (
                      <span
                        className="text-[11px] font-bold tabular-nums shrink-0 px-1"
                        style={{ color: inChatMatchingIds.length > 0 ? palette.accent : palette.textMuted }}
                      >
                        {inChatMatchingIds.length > 0
                          ? `${inChatMatchPos + 1} / ${inChatMatchingIds.length}`
                          : '0 / 0'}
                      </span>
                    )}
                    <button
                      type="button"
                      disabled={inChatMatchingIds.length === 0}
                      onClick={() => stepInChatSearch(-1)}
                      {...tipProps('Coincidencia anterior')}
                      className="w-7 h-7 rounded-md flex items-center justify-center cursor-pointer disabled:opacity-35"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <ChevronUp className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={inChatMatchingIds.length === 0}
                      onClick={() => stepInChatSearch(1)}
                      {...tipProps('Siguiente coincidencia')}
                      className="w-7 h-7 rounded-md flex items-center justify-center cursor-pointer disabled:opacity-35"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <ChevronDown className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setGlobalSearchQuery(inChatSearchQuery);
                        setShowGlobalSearch(true);
                      }}
                      className="h-7 px-2.5 rounded-md text-[11px] font-semibold cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.accent,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Global (Ctrl+K)
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setShowInChatSearch(false);
                        setInChatSearchQuery('');
                        setActiveSearchMsgId(null);
                      }}
                      className="w-7 h-7 rounded-md flex items-center justify-center cursor-pointer"
                      style={{ color: palette.textPrimary }}
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              )}
              <div
                ref={chatScrollRef}
                onScroll={(e) => {
                  const el = e.currentTarget;
                  const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
                  setShowScrollToBottom(distFromBottom > 120);
                }}
                className={`flex-1 min-h-0 overflow-y-auto px-3 pb-3 flex flex-col gap-1.5 ${showInChatSearch ? 'pt-14' : 'pt-3'}`}
              >
              {visibleMessages.length === 0 ? (
                <div className="m-auto text-center max-w-md px-6 py-10 flex flex-col items-center gap-2">
                  <MessageSquare className="w-8 h-8" style={{ color: palette.textMuted }} />
                  <div className="text-[15px] font-semibold" style={{ color: palette.textPrimary }}>
                    Inicio de la conversación
                  </div>
                  <div className="text-[13px]" style={{ color: palette.textSecondary }}>
                    Envía un mensaje, arrastra archivos a la ventana o usa comandos (/msg, /me, /join, /help).
                  </div>
                </div>
              ) : (
                visibleMessages.map((msg, idx) => {
                  const padPy =
                    activeSettings.messageDensity === 1
                      ? 'py-0.5'
                      : activeSettings.messageDensity === 2
                        ? 'py-1.5'
                        : 'py-1';
                  const radiusCss =
                    activeSettings.bubbleRadius === 0
                      ? '3px'
                      : activeSettings.bubbleRadius === 2
                        ? '15px'
                        : '8px';
                  const isSearchActive = activeSearchMsgId !== null && msg.msgId === activeSearchMsgId;
                  const isSearchMatch = inChatMatchingIds.includes(msg.msgId) && !isSearchActive;

                  if (msg.isSystem) {
                    return (
                      <div
                        key={`${msg.timestamp}-${idx}`}
                        ref={(el) => {
                          if (msg.msgId > 0) msgElementRefs.current[msg.msgId] = el;
                        }}
                        className="flex justify-center py-1 px-4"
                      >
                        <div
                          className="max-w-[86%] px-3.5 py-2 rounded-md text-xs text-center whitespace-pre-wrap break-words [overflow-wrap:anywhere] leading-relaxed"
                          style={{
                            background: hasCustomChatBg ? palette.glassSurface : palette.bgSurfaceAlt,
                            color: palette.textSecondary,
                            border: `1px solid ${palette.borderSubtle}`,
                          }}
                        >
                          {msg.timestamp ? `${msg.timestamp} · ${msg.text}` : msg.text}
                        </div>
                      </div>
                    );
                  }

                  const avatarUrl = resolveSenderAvatar(msg);
                  const isDeleted = Boolean(msg.isDeleted);
                  const inSelectionMode = selectedMsgIds.length > 0;
                  const isSelected = msg.msgId > 0 && selectedMsgIds.includes(msg.msgId);
                  const canEdit =
                    !isDeleted &&
                    msg.isOwn &&
                    !msg.imageUrl &&
                    !msg.folderTitle &&
                    !msg.fileTitle &&
                    !msg.audioTitle &&
                    Boolean(msg.text);
                  const isWa = layoutStyle === 4;
                  const isTg = layoutStyle === 5;
                  const isMessenger = isWa || isTg;
                  const isAudioPlaying = playingAudioMsgId === msg.msgId;
                  const openMsgContext = (e: React.MouseEvent) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setContextMessage({ msg, x: e.clientX, y: e.clientY });
                  };
                  const handleMsgClick = (e: React.MouseEvent) => {
                    if (msg.msgId > 0 && (inSelectionMode || e.ctrlKey || e.metaKey)) {
                      e.stopPropagation();
                      toggleSelectMessage(msg.msgId);
                    }
                  };
                  const senderPeer =
                    (msg.senderId ? peers.find((p) => p.peerId === msg.senderId) : undefined) ??
                    peers.find((p) => p.nickname === msg.sender);
                  const canOpenSenderDm =
                    !msg.isOwn && !msg.isSystem && Boolean(senderPeer || msg.senderId);
                  const openSenderDm = (e: React.MouseEvent) => {
                    if (!canOpenSenderDm) return;
                    e.stopPropagation();
                    const pid = senderPeer?.peerId || msg.senderId || '';
                    const pnick = senderPeer?.nickname || msg.sender;
                    if (pid) openPrivateChat(pid, pnick);
                  };

                  const selectionCheckbox = inSelectionMode && msg.msgId > 0 ? (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleSelectMessage(msg.msgId);
                      }}
                      className="w-5 h-5 mt-1 rounded flex items-center justify-center shrink-0 cursor-pointer transition"
                      style={{
                        background: isSelected ? palette.accent : palette.bgControl,
                        border: `1.5px solid ${isSelected ? palette.accent : palette.borderStrong}`,
                        color: isSelected ? palette.accentFg : 'transparent',
                      }}
                    >
                      <Check className="w-3.5 h-3.5" />
                    </button>
                  ) : null;

                  const quoteBlock = !isDeleted && msg.replyText ? (
                    <div
                      className="mb-1.5 px-2.5 py-1.5 rounded-md border-l-[3px] flex flex-col gap-0.5"
                      style={{
                        background: isDark ? 'rgba(0,0,0,0.22)' : 'rgba(0,0,0,0.05)',
                        borderLeftColor: isWa
                          ? '#25D366'
                          : isTg
                            ? palette.tgTick
                            : palette.accent,
                      }}
                    >
                      {msg.replySender && (
                        <span
                          className="text-[11px] font-bold truncate"
                          style={{
                            color: isWa
                              ? '#25D366'
                              : isTg
                                ? palette.tgTick
                                : palette.accent,
                          }}
                        >
                          {msg.replySender}
                        </span>
                      )}
                      <span
                        className="text-[11px] truncate"
                        style={{ color: palette.textSecondary }}
                      >
                        {msg.replyText}
                      </span>
                    </div>
                  ) : null;

                  const mediaBlocks = isDeleted ? null : (
                    <>
                      {msg.imageUrl && (
                        <div className="mt-1">
                          <div
                            onClick={(e) => {
                              e.stopPropagation();
                              if (inSelectionMode || e.ctrlKey || e.metaKey) {
                                if (msg.msgId > 0) toggleSelectMessage(msg.msgId);
                                return;
                              }
                              openSimulatedPath('Imagen', msg.savedPath, false);
                            }}
                            onContextMenu={openMsgContext}
                            className="relative inline-block rounded-md overflow-hidden border max-w-[300px] cursor-pointer"
                            style={{
                              background: palette.bgBase,
                              borderColor: palette.borderSubtle,
                            }}
                          >
                            <img
                              src={msg.imageUrl}
                              alt="Imagen enviada"
                              onContextMenu={openMsgContext}
                              className="max-h-[200px] w-auto object-contain block"
                            />
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                revealSimulatedPath('Imagen', msg.savedPath);
                              }}
                              onContextMenu={openMsgContext}
                              className="absolute bottom-1.5 right-1.5 h-6 px-2 rounded-md inline-flex items-center gap-1 text-[10px] font-semibold cursor-pointer shadow transition hover:opacity-95"
                              style={{
                                background: activeSettings.glassEffect ? palette.glassBase : palette.bgBase,
                                backdropFilter: activeSettings.glassEffect ? 'blur(12px)' : 'none',
                                color: palette.accent,
                                border: `1px solid ${palette.glassBorder}`,
                              }}
                            >
                              <FolderOpen className="w-3 h-3" />
                              <span>Ubicación</span>
                            </button>
                          </div>
                        </div>
                      )}

                      {msg.folderTitle && (
                        <div
                          onClick={(e) => {
                            e.stopPropagation();
                            if (inSelectionMode || e.ctrlKey || e.metaKey) {
                              if (msg.msgId > 0) toggleSelectMessage(msg.msgId);
                              return;
                            }
                            openSimulatedPath(msg.folderTitle || 'Carpeta', msg.savedPath, true);
                          }}
                          onContextMenu={openMsgContext}
                          className="mt-1 p-2.5 rounded-lg border flex items-center gap-2.5 cursor-pointer transition hover:opacity-95 max-w-[310px]"
                          style={{
                            background: isDark ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.03)',
                            borderColor: palette.borderSubtle,
                          }}
                        >
                          <div
                            className="w-9 h-9 rounded-md flex items-center justify-center shrink-0"
                            style={{
                              background: `${palette.accent}22`,
                              color: palette.accent,
                            }}
                          >
                            <Folder className="w-4.5 h-4.5" />
                          </div>
                          <div className="min-w-0 flex-1">
                            <div
                              className="text-xs font-bold truncate"
                              style={{ color: palette.textPrimary }}
                            >
                              {msg.folderTitle}
                            </div>
                            <div className="text-[11px]" style={{ color: palette.textSecondary }}>
                              Carpeta{msg.folderCount ? ` · ${msg.folderCount} archivos` : ''}
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              revealSimulatedPath(msg.folderTitle || 'Carpeta', msg.savedPath);
                            }}
                            {...tipProps('Abrir ubicación')}
                            className="w-7 h-7 rounded flex items-center justify-center cursor-pointer shrink-0"
                            style={{
                              background: palette.bgControl,
                              color: palette.accent,
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      )}

                      {msg.fileTitle && (
                        <div
                          onClick={(e) => {
                            e.stopPropagation();
                            if (inSelectionMode || e.ctrlKey || e.metaKey) {
                              if (msg.msgId > 0) toggleSelectMessage(msg.msgId);
                              return;
                            }
                            openSimulatedPath(msg.fileTitle || 'Archivo', msg.savedPath, false);
                          }}
                          onContextMenu={openMsgContext}
                          className="mt-1 p-2.5 rounded-lg border flex items-center gap-2.5 cursor-pointer transition hover:opacity-95 max-w-[310px]"
                          style={{
                            background: isDark ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.03)',
                            borderColor: palette.borderSubtle,
                          }}
                        >
                          <div
                            className="w-9 h-9 rounded-md flex items-center justify-center shrink-0"
                            style={{
                              background: `${palette.accent}22`,
                              color: palette.accent,
                            }}
                          >
                            <FileText className="w-4.5 h-4.5" />
                          </div>
                          <div className="min-w-0 flex-1">
                            <div
                              className="text-xs font-bold truncate"
                              style={{ color: palette.textPrimary }}
                            >
                              {msg.fileTitle}
                            </div>
                            <div className="text-[11px]" style={{ color: palette.textSecondary }}>
                              {msg.fileMeta || 'Archivo'}
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              revealSimulatedPath(msg.fileTitle || 'Archivo', msg.savedPath);
                            }}
                            {...tipProps('Abrir ubicación')}
                            className="w-7 h-7 rounded flex items-center justify-center cursor-pointer shrink-0"
                            style={{
                              background: palette.bgControl,
                              color: palette.accent,
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      )}

                      {msg.audioTitle && (
                        <div
                          onContextMenu={openMsgContext}
                          className="mt-1 p-2 rounded-lg border flex items-center gap-2.5 min-w-[220px] max-w-[300px]"
                          style={{
                            background: isDark ? 'rgba(0,0,0,0.22)' : 'rgba(0,0,0,0.04)',
                            borderColor: palette.borderSubtle,
                          }}
                        >
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              if (inSelectionMode || e.ctrlKey || e.metaKey) {
                                if (msg.msgId > 0) toggleSelectMessage(msg.msgId);
                                return;
                              }
                              toggleAudioPlay(msg);
                            }}
                            {...tipProps(isAudioPlaying ? 'Detener audio' : 'Reproducir audio')}
                            className="w-8.5 h-8.5 rounded-full flex items-center justify-center shrink-0 cursor-pointer transition hover:scale-105"
                            style={{
                              background: isWa ? '#25D366' : palette.accent,
                              color: palette.accentFg,
                            }}
                          >
                            {isAudioPlaying ? (
                              <Square className="w-3.5 h-3.5" />
                            ) : (
                              <Play className="w-3.5 h-3.5 ml-0.5" />
                            )}
                          </button>
                          <div className="min-w-0 flex-1 flex flex-col gap-1">
                            <div className="flex items-center justify-between gap-2">
                              <span
                                className="text-xs font-semibold truncate flex items-center gap-1"
                                style={{ color: palette.textPrimary }}
                              >
                                <Volume2 className="w-3 h-3 shrink-0" />
                                <span className="truncate">{msg.audioTitle}</span>
                              </span>
                              <span
                                className="text-[11px] font-mono shrink-0"
                                style={{ color: palette.textMuted }}
                              >
                                {msg.audioDuration || '00:05'}
                              </span>
                            </div>
                            <div
                              className="h-1.5 rounded-full overflow-hidden"
                              style={{ background: palette.borderSubtle }}
                            >
                              <div
                                className="h-full rounded-full transition-all duration-300"
                                style={{
                                  width: isAudioPlaying ? '78%' : '28%',
                                  background: isWa ? '#25D366' : palette.accent,
                                }}
                              />
                            </div>
                          </div>
                        </div>
                      )}
                    </>
                  );

                  const actionToolbar = (
                    <div className="flex items-center gap-0.5 shrink-0">
                      {!isDeleted && msg.msgId > 0 && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            handleToggleReaction(msg.msgId, '👍');
                          }}
                          {...tipProps('Reaccionar rápido 👍')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110 text-xs"
                        >
                          👍
                        </button>
                      )}
                      {!isDeleted && msg.msgId > 0 && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            handleTogglePin(msg.msgId);
                          }}
                          {...tipProps(msg.isPinned ? 'Desfijar mensaje' : 'Fijar mensaje')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: msg.isPinned ? palette.accent : palette.textSecondary }}
                        >
                          <Pin className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {!isDeleted && msg.msgId > 0 && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setReplyTo({
                              id: msg.msgId,
                              sender: msg.sender,
                              preview:
                                msg.text ||
                                msg.folderTitle ||
                                msg.fileTitle ||
                                msg.audioTitle ||
                                msg.poll?.question ||
                                msg.linkUrl ||
                                'Imagen',
                            });
                            composerRef.current?.focus();
                          }}
                          {...tipProps('Responder a este mensaje')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: palette.textSecondary }}
                        >
                          <Reply className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {!isDeleted && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            handleCopyMessage(msg);
                          }}
                          {...tipProps('Copiar texto del mensaje')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: palette.textSecondary }}
                        >
                          <Copy className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {!isDeleted && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setForwardItems([msg]);
                          }}
                          {...tipProps('Reenviar a otro canal o usuario')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: palette.textSecondary }}
                        >
                          <Forward className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {msg.msgId > 0 && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            toggleSelectMessage(msg.msgId);
                          }}
                          {...tipProps('Seleccionar mensaje')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: isSelected ? palette.accent : palette.textSecondary }}
                        >
                          <Check className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {canEdit && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setReplyTo(null);
                            setEditingMsg({ id: msg.msgId, original: msg.text });
                            setDraftText(msg.text);
                            composerRef.current?.focus();
                          }}
                          {...tipProps('Editar mensaje')}
                          className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                          style={{ color: palette.textSecondary }}
                        >
                          <Pencil className="w-3.5 h-3.5" />
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          handleDeleteMessage(msg);
                        }}
                        {...tipProps('Eliminar mensaje')}
                        className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                        style={{ color: palette.dangerFg }}
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  );

                  const pollBlock = !isDeleted && msg.poll ? (() => {
                    const totalVotes = Object.values(msg.poll.votes).reduce((acc, arr) => acc + arr.length, 0);
                    const myVotes = msg.poll.votes[settings.nickname] || [];
                    return (
                      <div
                        onContextMenu={openMsgContext}
                        className="mt-1.5 p-2.5 rounded-lg border flex flex-col gap-2 min-w-[240px]"
                        style={{
                          background: isDark ? 'rgba(0,0,0,0.22)' : 'rgba(0,0,0,0.03)',
                          borderColor: palette.borderSubtle,
                        }}
                      >
                        <div className="flex items-center gap-1.5 text-xs font-bold" style={{ color: palette.textPrimary }}>
                          <BarChart2 className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
                          <span>{msg.poll.question}</span>
                        </div>
                        <div className="flex flex-col gap-1.5">
                          {msg.poll.options.map((opt, optIdx) => {
                            const count = Object.values(msg.poll!.votes).filter((v) => v.includes(optIdx)).length;
                            const pct = totalVotes > 0 ? Math.round((count / totalVotes) * 100) : 0;
                            const voted = myVotes.includes(optIdx);
                            return (
                              <button
                                key={`${msg.poll!.id}-${optIdx}`}
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleVotePoll(msg.msgId, optIdx);
                                }}
                                className="relative overflow-hidden px-2.5 py-1.5 rounded-md border text-left text-xs cursor-pointer transition"
                                style={{
                                  borderColor: voted ? palette.accent : palette.borderSubtle,
                                  background: palette.bgBase,
                                }}
                              >
                                <span
                                  className="absolute inset-y-0 left-0 transition-all"
                                  style={{
                                    width: `${pct}%`,
                                    background: voted ? `${palette.accent}33` : `${palette.accent}1A`,
                                  }}
                                />
                                <span className="relative flex items-center justify-between gap-2">
                                  <span className={voted ? 'font-bold' : 'font-medium'} style={{ color: palette.textPrimary }}>
                                    {voted ? '✓ ' : ''}{opt}
                                  </span>
                                  <span className="text-[11px] tabular-nums font-semibold" style={{ color: palette.textSecondary }}>
                                    {count} ({pct}%)
                                  </span>
                                </span>
                              </button>
                            );
                          })}
                        </div>
                        <div className="text-[10px] tabular-nums" style={{ color: palette.textMuted }}>
                          {totalVotes} voto(s) · {msg.poll.allowMultiple ? 'Múltiple' : 'Opción única'}
                        </div>
                      </div>
                    );
                  })() : null;

                  const reactionsBlock = !isDeleted && msg.reactions && Object.keys(msg.reactions).length > 0 ? (
                    <div className="mt-1.5 flex flex-wrap items-center gap-1">
                      {Object.entries(msg.reactions).map(([em, users]) => {
                        const mine = users.includes(settings.nickname);
                        return (
                          <button
                            key={em}
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              handleToggleReaction(msg.msgId, em);
                            }}
                            title={users.join(', ')}
                            className="h-6 px-2 rounded-full text-[11px] inline-flex items-center gap-1 cursor-pointer transition"
                            style={{
                              background: mine ? palette.bgSelected : palette.bgControl,
                              border: `1px solid ${mine ? palette.accent : palette.borderSubtle}`,
                              color: palette.textPrimary,
                            }}
                          >
                            <span>{em}</span>
                            <span className="tabular-nums font-bold">{users.length}</span>
                          </button>
                        );
                      })}
                    </div>
                  ) : null;

                  const deliveryBadge = msg.isOwn && !isDeleted ? (
                    msg.deliveryStatus === 0 ? (
                      <span className="inline-flex items-center gap-0.5 text-[10px]" style={{ color: '#F59E0B' }} title="En cola offline">
                        <Clock className="w-3 h-3" />
                      </span>
                    ) : msg.deliveryStatus === 1 ? (
                      <Check className="w-3.5 h-3.5" style={{ color: palette.textMuted }} />
                    ) : (
                      <CheckCheck
                        className="w-3.5 h-3.5"
                        style={{ color: isWa ? palette.waTick : isTg ? palette.tgTick : palette.accent }}
                      />
                    )
                  ) : null;

                  const deletedTombstoneBlock = isDeleted ? (
                    <div
                      className="flex items-center gap-1.5 italic text-xs py-0.5"
                      style={{ color: palette.textMuted }}
                    >
                      <Ban className="w-3.5 h-3.5 shrink-0" />
                      <span>{msg.text || 'Se eliminó este mensaje'}</span>
                    </div>
                  ) : null;

                  if (layoutStyle === 3) {
                    return (
                      <div
                        key={`${msg.msgId}-${idx}`}
                        ref={(el) => {
                          if (msg.msgId > 0) msgElementRefs.current[msg.msgId] = el;
                        }}
                        onClick={handleMsgClick}
                        onContextMenu={openMsgContext}
                        className={`group relative flex flex-wrap items-baseline gap-x-2 gap-y-0.5 px-3 ${padPy} rounded hover:bg-white/5 transition min-w-0`}
                        style={{
                          background: isSelected || isSearchActive
                            ? palette.bgSelected
                            : isSearchMatch
                              ? palette.infoBg
                              : undefined,
                          boxShadow: isSelected || isSearchActive ? `inset 0 0 0 1px ${palette.accent}` : undefined,
                        }}
                      >
                        {selectionCheckbox}
                        {msg.timestamp && (
                          <span className="text-[11px] font-mono shrink-0" style={{ color: palette.textMuted }}>
                            [{msg.timestamp}]
                          </span>
                        )}
                        <span
                          onClick={openSenderDm}
                          title={canOpenSenderDm ? `Abrir chat privado con ${msg.sender}` : undefined}
                          className={`text-xs font-bold shrink-0 ${canOpenSenderDm ? 'cursor-pointer hover:underline' : ''}`}
                          style={{ color: msg.isOwn ? palette.accent : palette.channelAccent }}
                        >
                          &lt;{msg.sender}&gt;
                        </span>
                        <span
                          className={`flex-1 min-w-0 whitespace-pre-wrap break-words [overflow-wrap:anywhere] leading-snug ${isDeleted ? 'italic' : ''}`}
                          style={{ fontSize: `${fontPx}px`, color: isDeleted ? palette.textMuted : palette.textPrimary }}
                        >
                          {isDeleted
                            ? `⊘ ${msg.text || 'Se eliminó este mensaje'}`
                            : (
                              <>
                                {msg.replyText ? `[Cita ${msg.replySender}: ${msg.replyText}] ` : ''}
                                {msg.folderTitle
                                  ? `[Carpeta: ${msg.folderTitle}]`
                                  : msg.fileTitle
                                    ? `[Archivo: ${msg.fileTitle}]`
                                    : msg.audioTitle
                                      ? `[Audio: ${msg.audioTitle} (${msg.audioDuration || '00:05'})]`
                                      : msg.text}
                                {msg.isEdited && (
                                  <span className="ml-1.5 text-[10px] italic" style={{ color: palette.textMuted }}>
                                    (editado)
                                  </span>
                                )}
                              </>
                            )}
                        </span>
                        {!inSelectionMode && (
                          <div
                            className="flex items-center px-1.5 py-0.5 rounded-md shadow-md opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto transition-opacity duration-150"
                            style={{ background: palette.glassBase, backdropFilter: 'blur(12px)', border: `1px solid ${palette.glassBorder}` }}
                          >
                            {actionToolbar}
                          </div>
                        )}
                      </div>
                    );
                  }

                  if (layoutStyle === 2) {
                    return (
                      <div
                        key={`${msg.msgId}-${idx}`}
                        ref={(el) => {
                          if (msg.msgId > 0) msgElementRefs.current[msg.msgId] = el;
                        }}
                        onClick={handleMsgClick}
                        onContextMenu={openMsgContext}
                        className={`flex items-start gap-2 px-2 ${padPy} min-w-0`}
                      >
                        {selectionCheckbox}
                        <div
                          className="group relative flex-1 min-w-0 px-3.5 py-2.5 transition"
                          style={{
                            borderRadius: radiusCss,
                            background: isSelected || isSearchActive
                              ? palette.bgSelected
                              : msg.isOwn
                                ? palette.ownBubbleBg
                                : hasCustomChatBg
                                  ? palette.glassSurface
                                  : palette.bgSurface,
                            border: `${isSelected || isSearchActive ? '2px' : '1px'} solid ${
                              isSelected || isSearchActive || isSearchMatch
                                ? palette.accent
                                : msg.isOwn
                                  ? palette.ownBubbleBorder
                                  : palette.borderSubtle
                            }`,
                          }}
                        >
                          <div className="flex items-center flex-wrap gap-2 mb-1 min-w-0">
                            {activeSettings.showAvatarsInChat && (
                              <div
                                onClick={openSenderDm}
                                title={canOpenSenderDm ? `Abrir chat privado con ${msg.sender}` : undefined}
                                className={`w-6 h-6 rounded-full flex items-center justify-center overflow-hidden shrink-0 ${
                                  canOpenSenderDm ? 'cursor-pointer hover:scale-105 transition' : ''
                                }`}
                                style={{
                                  background: palette.bgBase,
                                  border: `1px solid ${palette.borderSubtle}`,
                                  color: palette.accent,
                                }}
                              >
                                {avatarUrl ? (
                                  <img src={avatarUrl} alt={msg.sender} className="w-full h-full object-cover" />
                                ) : (
                                  <User className="w-3.5 h-3.5" />
                                )}
                              </div>
                            )}
                            <span
                              onClick={openSenderDm}
                              title={canOpenSenderDm ? `Abrir chat privado con ${msg.sender}` : undefined}
                              className={`text-xs font-bold truncate ${canOpenSenderDm ? 'cursor-pointer hover:underline' : ''}`}
                              style={{ color: msg.isOwn ? palette.accent : palette.textPrimary }}
                            >
                              {msg.sender}
                            </span>
                            {msg.timestamp && (
                              <span className="text-[11px] shrink-0" style={{ color: palette.textMuted }}>
                                {msg.timestamp}
                              </span>
                            )}
                            {!isDeleted && msg.isEdited && (
                              <span className="text-[10px] italic shrink-0" style={{ color: palette.textMuted }}>
                                (editado)
                              </span>
                            )}
                          </div>
                          {!inSelectionMode && (
                            <div
                              className="flex items-center absolute top-1.5 right-2 z-10 px-1.5 py-0.5 rounded-lg shadow-lg opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto transition-opacity duration-150"
                              style={{
                                background: palette.glassBase,
                                backdropFilter: 'blur(14px)',
                                border: `1px solid ${palette.glassBorder}`,
                              }}
                            >
                              {actionToolbar}
                            </div>
                          )}
                          {isDeleted ? (
                            deletedTombstoneBlock
                          ) : (
                            <>
                              {quoteBlock}
                              {mediaBlocks}
                              {msg.text && renderMarkdownContent(`${msg.msgId}-${idx}-card`, msg.text)}
                              {pollBlock}
                              {reactionsBlock}
                              {msg.isOwn && (
                                <div className="mt-1 flex justify-end">{deliveryBadge}</div>
                              )}
                            </>
                          )}
                        </div>
                      </div>
                    );
                  }

                  const isBubbles = layoutStyle === 1 || isMessenger;
                  const bubbleBg = isWa
                    ? msg.isOwn
                      ? palette.waOwnBg
                      : palette.waOtherBg
                    : isTg
                      ? msg.isOwn
                        ? palette.tgOwnBg
                        : palette.tgOtherBg
                      : !isBubbles
                        ? hasCustomChatBg
                          ? palette.glassSurface
                          : 'transparent'
                        : msg.isOwn
                          ? palette.ownBubbleBg
                          : hasCustomChatBg
                            ? palette.glassSurface
                            : palette.bgSurface;
                  const bubbleBorder = isSelected || isSearchActive || isSearchMatch
                    ? palette.accent
                    : isWa
                      ? msg.isOwn
                        ? palette.waOwnBorder
                        : palette.borderSubtle
                      : isTg
                        ? msg.isOwn
                          ? palette.tgOwnBorder
                          : palette.borderSubtle
                        : isBubbles
                          ? msg.isOwn
                            ? palette.ownBubbleBorder
                            : palette.borderSubtle
                          : hasCustomChatBg
                            ? palette.glassBorder
                            : 'transparent';

                  return (
                    <div
                      key={`${msg.msgId}-${idx}`}
                      ref={(el) => {
                        if (msg.msgId > 0) msgElementRefs.current[msg.msgId] = el;
                      }}
                      onClick={handleMsgClick}
                      onContextMenu={openMsgContext}
                      className={`flex items-start gap-2 px-2 ${padPy} min-w-0 ${
                        msg.isOwn && isBubbles ? 'justify-end' : 'justify-start'
                      }`}
                    >
                      {selectionCheckbox}
                      {activeSettings.showAvatarsInChat && !(msg.isOwn && isBubbles) && (
                        <div
                          onClick={openSenderDm}
                          title={canOpenSenderDm ? `Abrir chat privado con ${msg.sender}` : undefined}
                          className={`w-7.5 h-7.5 rounded-full flex items-center justify-center overflow-hidden shrink-0 mt-0.5 ${
                            canOpenSenderDm ? 'cursor-pointer hover:scale-105 transition' : ''
                          }`}
                          style={{
                            background: palette.bgSurface,
                            border: `1px solid ${palette.borderSubtle}`,
                            color: palette.accent,
                          }}
                        >
                          {avatarUrl ? (
                            <img src={avatarUrl} alt={msg.sender} className="w-full h-full object-cover" />
                          ) : (
                            <User className="w-4 h-4" />
                          )}
                        </div>
                      )}

                      <div
                        className={`group relative min-w-0 ${isBubbles ? 'max-w-[85%] sm:max-w-[76%]' : 'flex-1'} px-3 py-2 transition shadow-xs`}
                        style={{
                          borderRadius: isMessenger
                            ? msg.isOwn
                              ? '14px 4px 14px 14px'
                              : '4px 14px 14px 14px'
                            : isBubbles
                              ? radiusCss
                              : '6px',
                          background: isSelected || isSearchActive ? palette.bgSelected : bubbleBg,
                          border: `${isSelected || isSearchActive ? '2px' : '1px'} solid ${bubbleBorder}`,
                        }}
                      >
                        <div className="flex items-center flex-wrap gap-1.5 mb-1 min-w-0">
                          <span
                            onClick={openSenderDm}
                            title={canOpenSenderDm ? `Abrir chat privado con ${msg.sender}` : undefined}
                            className={`text-xs font-bold truncate ${canOpenSenderDm ? 'cursor-pointer hover:underline' : ''}`}
                            style={{
                              color: isWa
                                ? msg.isOwn
                                  ? '#25D366'
                                  : '#34B7F1'
                                : isTg
                                  ? palette.tgTick
                                  : msg.isOwn
                                    ? palette.accent
                                    : palette.textPrimary,
                            }}
                          >
                            {msg.sender}
                          </span>
                          {!isMessenger && msg.timestamp && (
                            <span className="text-[11px] tabular-nums shrink-0" style={{ color: palette.textMuted }}>
                              {msg.timestamp}
                            </span>
                          )}
                          {!isDeleted && msg.isEdited && (
                            <span className="text-[10px] italic shrink-0" style={{ color: palette.textMuted }}>
                              (editado)
                            </span>
                          )}
                        </div>
                        {!inSelectionMode && (
                          <div
                            className="flex items-center absolute top-1.5 right-2 z-10 px-1.5 py-0.5 rounded-lg shadow-lg opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto transition-opacity duration-150"
                            style={{
                              background: palette.glassBase,
                              backdropFilter: 'blur(14px)',
                              border: `1px solid ${palette.glassBorder}`,
                            }}
                          >
                            {actionToolbar}
                          </div>
                        )}

                        {isDeleted ? (
                          deletedTombstoneBlock
                        ) : (
                          <>
                            {quoteBlock}
                            {mediaBlocks}

                            {msg.text && renderMarkdownContent(`${msg.msgId}-${idx}-bubble`, msg.text)}
                            {pollBlock}

                            {msg.linkUrl && !msg.imageUrl && !msg.text.includes(msg.linkUrl) && (
                              <div className="mt-1.5 inline-flex max-w-full">
                                <span
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    showNotice(`Enlace: ${msg.linkUrl}`);
                                  }}
                                  className="inline-flex items-center gap-1.5 px-2 py-1 rounded text-xs font-semibold cursor-pointer max-w-full"
                                  style={{
                                    background: palette.bgSurfaceAlt,
                                    color: palette.accent,
                                    border: `1px solid ${palette.borderSubtle}`,
                                  }}
                                >
                                  <LinkIcon className="w-3.5 h-3.5 shrink-0" />
                                  <span className="truncate">{msg.linkUrl}</span>
                                </span>
                              </div>
                            )}

                            {reactionsBlock}

                            {(isMessenger || msg.isOwn || msg.isPinned) && (
                              <div className="mt-1 flex items-center justify-end gap-1.5">
                                {msg.isPinned && (
                                  <span className="text-[10px] inline-flex items-center gap-0.5" style={{ color: palette.accent }}>
                                    <Pin className="w-2.5 h-2.5" />
                                    Fijado
                                  </span>
                                )}
                                {isMessenger && msg.timestamp && (
                                  <span className="text-[10px] tabular-nums" style={{ color: palette.textMuted }}>
                                    {msg.timestamp}
                                  </span>
                                )}
                                {deliveryBadge}
                              </div>
                            )}
                          </>
                        )}
                      </div>

                      {activeSettings.showAvatarsInChat && msg.isOwn && isBubbles && (
                        <div
                          className="w-7.5 h-7.5 rounded-full flex items-center justify-center overflow-hidden shrink-0 mt-0.5"
                          style={{
                            background: palette.bgSurface,
                            border: `1px solid ${palette.borderSubtle}`,
                            color: palette.accent,
                          }}
                        >
                          {avatarUrl ? (
                            <img src={avatarUrl} alt={msg.sender} className="w-full h-full object-cover" />
                          ) : (
                            <User className="w-4 h-4" />
                          )}
                        </div>
                      )}
                    </div>
                  );
                })
              )}
              <div ref={chatBottomRef} />
              </div>

              {showScrollToBottom && (
                <button
                  type="button"
                  onClick={() => {
                    setActiveSearchMsgId(null);
                    chatBottomRef.current?.scrollIntoView({ behavior: 'smooth' });
                  }}
                  {...tipProps('Ir al mensaje más reciente')}
                  className="absolute bottom-3.5 right-4 w-10 h-10 rounded-full flex items-center justify-center shadow-xl cursor-pointer transition-all duration-150 hover:scale-110"
                  style={{
                    background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
                    backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                    WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                    color: palette.accent,
                    border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                  }}
                >
                  <ChevronDown className="w-5 h-5" />
                </button>
              )}
            </div>

            {/* Indicador Escribiendo */}
            {typingHint && (
              <div
                className="px-5 pb-1 text-xs italic"
                style={{ color: palette.textMuted }}
              >
                {typingHint}
              </div>
            )}

            {/* Barra Flotante de Selección Múltiple */}
            {selectedMsgIds.length > 0 && (
              <div className="px-4 pb-1.5">
                <div
                  className="px-3 py-2 rounded-xl flex flex-wrap items-center gap-2 shadow-lg"
                  style={{
                    background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
                    backdropFilter: activeSettings.glassEffect ? 'blur(16px)' : 'none',
                    border: `1px solid ${palette.accent}`,
                  }}
                >
                  <button
                    type="button"
                    onClick={clearSelection}
                    {...tipProps('Cancelar selección (Esc)')}
                    className="w-7 h-7 rounded-md flex items-center justify-center cursor-pointer hover:opacity-80"
                    style={{ color: palette.textPrimary }}
                  >
                    <X className="w-4 h-4" />
                  </button>
                  <span
                    className="text-xs font-bold flex-1 min-w-[120px]"
                    style={{ color: palette.accent }}
                  >
                    {selectedMsgIds.length === 1
                      ? '1 mensaje seleccionado'
                      : `${selectedMsgIds.length} mensajes seleccionados`}
                  </span>
                  <button
                    type="button"
                    onClick={selectAllInScope}
                    className="h-7 px-2.5 rounded-md text-xs font-semibold cursor-pointer"
                    style={{
                      background: palette.bgControl,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    Todos
                  </button>
                  <button
                    type="button"
                    onClick={handleCopySelected}
                    className="h-7 px-2.5 rounded-md text-xs font-semibold inline-flex items-center gap-1 cursor-pointer"
                    style={{
                      background: palette.bgControl,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <Copy className="w-3.5 h-3.5" />
                    <span>Copiar</span>
                  </button>
                  <button
                    type="button"
                    onClick={handleOpenForwardSelected}
                    className="h-7 px-2.5 rounded-md text-xs font-semibold inline-flex items-center gap-1 cursor-pointer"
                    style={{
                      background: palette.bgControl,
                      color: palette.textPrimary,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <Forward className="w-3.5 h-3.5" />
                    <span>Reenviar</span>
                  </button>
                  <button
                    type="button"
                    onClick={handleDeleteSelected}
                    className="h-7 px-2.5 rounded-md text-xs font-semibold inline-flex items-center gap-1 cursor-pointer"
                    style={{
                      background: palette.dangerBg,
                      color: palette.dangerFg,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Eliminar</span>
                  </button>
                </div>
              </div>
            )}

            {/* Banner de Edición Activa */}
            {editingMsg && (
              <div className="px-4 pb-1.5">
                <div
                  className="p-2 rounded-md flex items-center gap-2.5"
                  style={{
                    background: palette.bgSurface,
                    border: `1px solid ${palette.accent}`,
                  }}
                >
                  <Pencil className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
                  <span
                    className="text-xs font-medium truncate flex-1"
                    style={{ color: palette.textPrimary }}
                  >
                    Editando mensaje: {editingMsg.original}
                  </span>
                  <button
                    type="button"
                    onClick={() => {
                      setEditingMsg(null);
                      setDraftText('');
                    }}
                    {...tipProps('Cancelar edición')}
                    className="p-1 cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )}

            {/* Preview de Respuesta */}
            {replyTo && !editingMsg && (
              <div className="px-4 pb-1.5">
                <div
                  className="p-2 rounded-md flex items-center gap-2.5"
                  style={{
                    background: palette.bgSurface,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <span
                    className="w-[3px] self-stretch rounded-full"
                    style={{ background: palette.accent }}
                  />
                  <span
                    className="text-xs truncate flex-1"
                    style={{ color: palette.textSecondary }}
                  >
                    Respondiendo a: {replyTo.preview}
                  </span>
                  <button
                    type="button"
                    onClick={() => setReplyTo(null)}
                    className="p-1 cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )}

            <input
              type="file"
              ref={chatImageInputRef}
              className="hidden"
              accept="image/*"
              multiple
              onChange={(e) => {
                handleSendChatImages(e.target.files);
                e.currentTarget.value = '';
              }}
            />
            <input
              type="file"
              ref={chatAudioInputRef}
              className="hidden"
              accept="audio/*,.wav,.mp3,.ogg"
              multiple
              onChange={(e) => {
                handleSendAudioFiles(e.target.files);
                e.currentTarget.value = '';
              }}
            />

            {/* Backdrop para cerrar popovers flotantes sin añadir fondo extra */}
            {(showAttachMenu || showEmojiPicker) && (
              <div
                className="fixed inset-0 z-20"
                onClick={() => {
                  setShowAttachMenu(false);
                  setShowEmojiPicker(false);
                }}
              />
            )}

            {/* Popover flotante Adjuntos (solo su propia área, efecto cristal) */}
            {showAttachMenu && (
              <div
                className="absolute bottom-[68px] left-4 z-30 w-72 p-1.5 rounded-lg flex flex-col gap-0.5 shadow-xl"
                style={{
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
                  backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                }}
              >
                <div className="px-2 py-1 text-[11px]" style={{ color: palette.textMuted }}>
                  {privateTargetId
                    ? `Destino: Privado · ${privateTargetNick}`
                    : `Destino: ${activeChannel} (todos los conectados)`}
                </div>
                <div className="h-[1px] my-0.5" style={{ background: palette.borderSubtle }} />
                <button
                  type="button"
                  onClick={() => {
                    setShowAttachMenu(false);
                    chatImageInputRef.current?.click();
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs font-semibold text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  style={{ color: palette.textPrimary }}
                >
                  <ImageIcon className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                  <span>Enviar imagen al chat...</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowAttachMenu(false);
                    chatAudioInputRef.current?.click();
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  style={{ color: palette.textPrimary }}
                >
                  <Volume2 className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                  <span>Enviar audio / nota (.wav, .mp3)...</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowAttachMenu(false);
                    simulateSendFile('Reporte_Red_LAN.pdf');
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  style={{ color: palette.textPrimary }}
                >
                  <FileText className="w-3.5 h-3.5" />
                  <span>Enviar archivo(s)...</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowAttachMenu(false);
                    simulateSendFolder('Fondos', 8);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  style={{ color: palette.textPrimary }}
                >
                  <Folder className="w-3.5 h-3.5" />
                  <span>Enviar carpeta...</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowAttachMenu(false);
                    simulateSendFile('Captura_Pantalla.bmp', '1.8 MB');
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  style={{ color: palette.textPrimary }}
                >
                  <Camera className="w-3.5 h-3.5" />
                  <span>Pegar captura (Portapapeles)</span>
                </button>
              </div>
            )}

            {/* Popover flotante Emojis Categorizado + botón Win+. */}
            {showEmojiPicker && (
              <div
                className="absolute bottom-[68px] left-4 z-30 w-[340px] max-w-[calc(100%-32px)] p-2 rounded-lg flex flex-col gap-2 shadow-xl"
                style={{
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
                  backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                }}
              >
                <div className="flex items-center gap-1">
                  {EMOJI_CATEGORIES.map((cat, idx) => (
                    <button
                      key={cat.icon}
                      type="button"
                      onClick={() => setEmojiCategory(idx)}
                      className="w-7.5 h-6.5 rounded flex items-center justify-center text-sm cursor-pointer"
                      style={{
                        background: emojiCategory === idx ? palette.bgSelected : 'transparent',
                      }}
                    >
                      {cat.icon}
                    </button>
                  ))}
                  <span className="flex-1" />
                  <button
                    type="button"
                    onClick={() => {
                      setShowEmojiPicker(false);
                      composerRef.current?.focus();
                      showNotice('En Windows nativo abre el panel con Win + . directamente sobre el campo de texto.');
                    }}
                    className="h-6.5 px-2 rounded text-[11px] font-semibold cursor-pointer"
                    style={{
                      background: palette.bgControl,
                      color: palette.accent,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    Windows (Win+.)
                  </button>
                </div>
                <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                <div className="grid grid-cols-8 gap-1">
                  {EMOJI_CATEGORIES[emojiCategory].items.map((em) => (
                    <button
                      key={em}
                      type="button"
                      onClick={() => {
                        setDraftText((t) => t + em);
                        setShowEmojiPicker(false);
                        composerRef.current?.focus();
                      }}
                      className="h-8 rounded flex items-center justify-center text-[17px] cursor-pointer hover:opacity-80"
                      style={{ background: 'transparent' }}
                    >
                      {em}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {/* Barra de Entrada Multilínea (estilo Fluent 2 Expressive o WhatsApp/Telegram) */}
            <div
              className="px-4 pt-1 pb-4 shrink-0"
              style={{
                background:
                  layoutStyle === 4
                    ? palette.waChatBg
                    : layoutStyle === 5
                      ? palette.tgChatBg
                      : 'transparent',
              }}
            >
              {isRecordingVoice ? (
                <div
                  className={`px-3 py-2 flex items-center gap-2.5 ${
                    layoutStyle === 4 || layoutStyle === 5 ? 'rounded-full' : 'rounded-2xl'
                  }`}
                  style={{
                    background: palette.bgInput,
                    border: `1px solid ${palette.dangerFg}`,
                  }}
                >
                  <span className={`w-2.5 h-2.5 rounded-full bg-red-500 shrink-0 ${reducedMotion ? '' : 'animate-pulse'}`} />
                  <span
                    className="text-xs font-mono tabular-nums font-bold shrink-0"
                    style={{ color: palette.dangerFg }}
                  >
                    Grabando audio · {formatMmSs(recordingSeconds)}
                  </span>
                  <span className="flex-1" />
                  <button
                    type="button"
                    onClick={cancelVoiceRecording}
                    {...tipProps('Cancelar grabación')}
                    className="h-8 px-2.5 rounded-full flex items-center gap-1 text-xs font-medium cursor-pointer"
                    style={{
                      background: palette.bgControl,
                      color: palette.dangerFg,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <X className="w-3.5 h-3.5" />
                    <span>Cancelar</span>
                  </button>
                  <button
                    type="button"
                    onClick={stopAndSendVoiceRecording}
                    {...tipProps('Enviar nota de voz')}
                    className="w-9 h-9 rounded-full flex items-center justify-center cursor-pointer shrink-0 transition"
                    style={{
                      background: layoutStyle === 4 ? '#25D366' : palette.accentSolid,
                      color: palette.accentFg,
                    }}
                  >
                    <Send className="w-4 h-4" />
                  </button>
                </div>
              ) : (
                <div className="flex items-end gap-2">
                  <div
                    className={`flex-1 px-2.5 py-1.5 flex items-center gap-1.5 shadow-xs ${
                      layoutStyle === 4 || layoutStyle === 5 ? 'rounded-[23px]' : 'rounded-[18px]'
                    }`}
                    style={{
                      background: palette.bgInput,
                      border: `1px solid ${
                        privateTargetId
                          ? palette.privateAccent
                          : activeChannel === '#Main'
                            ? palette.borderSubtle
                            : palette.channelAccent
                      }`,
                    }}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setShowAttachMenu(false);
                        setShowEmojiPicker((v) => !v);
                      }}
                      {...tipProps('Insertar emoji')}
                      className="w-8.5 h-8.5 rounded-full flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                      style={{
                        background: showEmojiPicker ? palette.bgSelected : 'transparent',
                        color: showEmojiPicker ? palette.accent : palette.textPrimary,
                      }}
                    >
                      <Smile className="w-4.5 h-4.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setShowEmojiPicker(false);
                        setShowAttachMenu((v) => !v);
                      }}
                      {...tipProps('Adjuntar imagen, audio, archivo o carpeta')}
                      className="w-8.5 h-8.5 rounded-full flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                      style={{
                        background: showAttachMenu ? palette.bgSelected : 'transparent',
                        color: showAttachMenu ? palette.accent : palette.textPrimary,
                      }}
                    >
                      <Paperclip className="w-4.5 h-4.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setShowAttachMenu(false);
                        setShowEmojiPicker(false);
                        setShowPollComposer((v) => !v);
                      }}
                      {...tipProps('Crear encuesta en este chat (/poll)')}
                      className="w-8.5 h-8.5 rounded-full flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                      style={{
                        background: showPollComposer ? palette.bgSelected : 'transparent',
                        color: showPollComposer ? palette.accent : palette.textPrimary,
                      }}
                    >
                      <BarChart2 className="w-4.5 h-4.5" />
                    </button>

                    <textarea
                      ref={composerRef}
                      rows={Math.min(4, Math.max(1, draftText.split('\n').length))}
                      value={draftText}
                      onChange={(e) => setDraftText(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' && !e.shiftKey) {
                          e.preventDefault();
                          handleSendInput(draftText);
                          setDraftText('');
                          setShowAttachMenu(false);
                          setShowEmojiPicker(false);
                        }
                      }}
                      placeholder={
                        editingMsg
                          ? 'Edita tu mensaje (Enter guarda)...'
                          : privateTargetId
                            ? `Mensaje PRIVADO para ${privateTargetNick}...`
                            : `Mensaje para ${activeChannel}...`
                      }
                      className="flex-1 bg-transparent outline-none resize-none py-1.5 px-1 leading-snug"
                      style={{
                        fontSize: `${fontPx}px`,
                        color: palette.textPrimary,
                      }}
                    />

                    {!(layoutStyle === 4 || layoutStyle === 5) && (
                      <button
                        type="button"
                        onClick={() => {
                          if (draftText.trim() || editingMsg) {
                            handleSendInput(draftText);
                            setDraftText('');
                            setShowAttachMenu(false);
                            setShowEmojiPicker(false);
                          } else {
                            startVoiceRecording();
                          }
                        }}
                        {...tipProps(
                          editingMsg
                            ? 'Guardar mensaje editado'
                            : draftText.trim()
                              ? 'Enviar mensaje'
                              : 'Grabar nota de voz',
                        )}
                        className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                        style={{
                          background: draftText.trim() ? palette.accent : 'transparent',
                          color: draftText.trim() ? palette.accentFg : palette.textPrimary,
                        }}
                      >
                        {editingMsg ? (
                          <Check className="w-4 h-4" />
                        ) : draftText.trim() ? (
                          <Send className="w-4 h-4" />
                        ) : (
                          <Mic className="w-4 h-4" />
                        )}
                      </button>
                    )}
                  </div>

                  {(layoutStyle === 4 || layoutStyle === 5) && (
                    <button
                      type="button"
                      onClick={() => {
                        if (draftText.trim() || editingMsg) {
                          handleSendInput(draftText);
                          setDraftText('');
                          setShowAttachMenu(false);
                          setShowEmojiPicker(false);
                        } else {
                          startVoiceRecording();
                        }
                      }}
                      {...tipProps(
                        editingMsg
                          ? 'Guardar mensaje editado'
                          : draftText.trim()
                            ? 'Enviar mensaje'
                            : 'Grabar nota de voz',
                      )}
                      className="w-10.5 h-10.5 rounded-full flex items-center justify-center cursor-pointer shrink-0 shadow-sm transition-all duration-150 hover:scale-105"
                      style={{
                        background:
                          layoutStyle === 4
                            ? '#25D366'
                            : layoutStyle === 5
                              ? palette.tgTick
                              : palette.accent,
                        color: '#FFFFFF',
                      }}
                    >
                      {editingMsg ? (
                        <Check className="w-4.5 h-4.5" />
                      ) : draftText.trim() ? (
                        <Send className="w-4.5 h-4.5" />
                      ) : (
                        <Mic className="w-4.5 h-4.5" />
                      )}
                    </button>
                  )}
                </div>
              )}
            </div>
          </main>

          {/* 3) PANEL DERECHO (DETALLES / TRANSFERENCIAS) */}
          {effectiveShowDetails && (
            <aside
              className="h-full shrink-0 flex flex-col p-3 gap-3 overflow-hidden"
              style={{
                width: `${panelWidth}px`,
                background: palette.bgSidebar,
                borderLeft: `1px solid ${palette.divider}`,
              }}
            >
              {/* Tabs Segmentados */}
              <div className="flex items-center gap-2 min-w-0">
                <div
                  className="flex-1 min-w-0 h-9 p-1 rounded-xl flex gap-1"
                  style={{
                    background: palette.surfaceLow,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <button
                    type="button"
                    onClick={() => setDetailsTab(0)}
                    className={`flex-1 min-w-0 px-1.5 rounded-lg text-xs cursor-pointer whitespace-nowrap truncate ${
                      detailsTab === 0 ? 'font-semibold shadow-xs' : 'font-medium'
                    }`}
                    style={{
                      background: detailsTab === 0 ? palette.surfaceHigh : 'transparent',
                      color: detailsTab === 0 ? palette.textPrimary : palette.textSecondary,
                    }}
                  >
                    Detalles
                  </button>
                  <button
                    type="button"
                    onClick={() => setDetailsTab(1)}
                    className={`flex-[1.15] min-w-0 px-1.5 rounded-lg text-xs cursor-pointer whitespace-nowrap flex items-center justify-center gap-1 ${
                      detailsTab === 1 ? 'font-semibold shadow-xs' : 'font-medium'
                    }`}
                    style={{
                      background: detailsTab === 1 ? palette.surfaceHigh : 'transparent',
                      color: detailsTab === 1 ? palette.textPrimary : palette.textSecondary,
                    }}
                  >
                    <span className="truncate">Envíos</span>
                    {transfers.length > 0 && (
                      <span
                        className="min-w-[16px] h-4 px-1 rounded-full text-[10px] font-bold inline-flex items-center justify-center leading-none shrink-0 tabular-nums"
                        style={{
                          background: detailsTab === 1 ? palette.accentSolid : palette.bgControl,
                          color: detailsTab === 1 ? palette.accentFg : palette.textSecondary,
                        }}
                      >
                        {transfers.length}
                      </span>
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => setDetailsTab(2)}
                    className={`flex-[1.1] min-w-0 px-1.5 rounded-lg text-xs cursor-pointer whitespace-nowrap flex items-center justify-center gap-1 ${
                      detailsTab === 2 ? 'font-semibold shadow-xs' : 'font-medium'
                    }`}
                    style={{
                      background: detailsTab === 2 ? palette.surfaceHigh : 'transparent',
                      color: detailsTab === 2 ? palette.textPrimary : palette.textSecondary,
                    }}
                  >
                    <span className="truncate">Buzón</span>
                    {dropzoneItems.length > 0 && (
                      <span
                        className="min-w-[16px] h-4 px-1 rounded-full text-[10px] font-bold inline-flex items-center justify-center leading-none shrink-0 tabular-nums"
                        style={{
                          background: detailsTab === 2 ? palette.accentSolid : palette.bgControl,
                          color: detailsTab === 2 ? palette.accentFg : palette.textSecondary,
                        }}
                      >
                        {dropzoneItems.length}
                      </span>
                    )}
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    if (windowSize.width < 960) {
                      setDetailsForcedOpen(false);
                    } else {
                      setUserHidDetails(true);
                    }
                  }}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0"
                  style={{ color: palette.textPrimary }}
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              {detailsTab === 0 ? (
                <div className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-3">
                  {!selectedPeer ? (
                    <div
                      className="p-4 rounded-lg text-center flex flex-col items-center gap-2"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <User className="w-7 h-7" style={{ color: palette.textMuted }} />
                      <div className="text-[13px] font-semibold" style={{ color: palette.textPrimary }}>
                        Selecciona un usuario
                      </div>
                      <div className="text-xs" style={{ color: palette.textSecondary }}>
                        Haz clic en cualquier contacto de la red para ver su IP, PeerId, estado de confianza TOFU y acciones rápidas.
                      </div>
                    </div>
                  ) : (
                    <div
                      className="p-3.5 rounded-lg flex flex-col gap-3"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <div className="flex items-center gap-3">
                        <div className="relative w-11 h-11 shrink-0">
                          <div
                            className="w-11 h-11 rounded-full flex items-center justify-center overflow-hidden"
                            style={{
                              background: palette.bgSelected,
                              border: `1px solid ${palette.borderStrong}`,
                              color: palette.accent,
                            }}
                          >
                            {selectedPeer.avatarUrl ? (
                              <img
                                src={selectedPeer.avatarUrl}
                                alt={selectedPeer.nickname}
                                className="w-full h-full object-cover"
                              />
                            ) : (
                              <User className="w-5.5 h-5.5" />
                            )}
                          </div>
                          <span
                            className="absolute bottom-0 right-0 w-3 h-3 rounded-full"
                            style={{
                              background: statusColor(selectedPeer.status),
                              border: `2px solid ${palette.bgSurface}`,
                            }}
                          />
                        </div>
                        <div className="min-w-0 flex-1">
                          <div
                            className="text-[15px] font-bold truncate"
                            style={{ color: palette.textPrimary }}
                          >
                            {selectedPeer.nickname}
                          </div>
                          <div className="text-xs" style={{ color: palette.textSecondary }}>
                            {selectedPeer.status}
                            {selectedPeer.statusMessage ? ` · ${selectedPeer.statusMessage}` : ''}
                          </div>
                        </div>
                      </div>

                      <div
                        className="p-2.5 rounded-md flex flex-col gap-1.5 text-xs"
                        style={{
                          background: palette.bgBase,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        <div className="text-[11px] font-semibold" style={{ color: palette.textMuted }}>
                          Peer ID (Huella)
                        </div>
                        <div className="break-all" style={{ color: palette.textPrimary }}>
                          {selectedPeer.peerId}
                        </div>
                        <div className="h-[1px] my-0.5" style={{ background: palette.borderSubtle }} />
                        <div className="text-[11px] font-semibold" style={{ color: palette.textMuted }}>
                          Dirección Red / QUIC
                        </div>
                        <div className="break-all" style={{ color: palette.textPrimary }}>
                          {selectedPeer.addr}
                        </div>
                        <div className="h-[1px] my-0.5" style={{ background: palette.borderSubtle }} />
                        <div className="text-[11px] font-semibold" style={{ color: palette.textMuted }}>
                          Confianza
                        </div>
                        <div
                          className="font-semibold"
                          style={{
                            color:
                              selectedPeer.trust === 'Verificado (TOFU)'
                                ? '#22C55E'
                                : palette.textPrimary,
                          }}
                        >
                          {selectedPeer.trust}
                        </div>
                      </div>

                      <div className="flex flex-col gap-1.5">
                        <button
                          type="button"
                          onClick={() => {
                            if (privateTargetId === selectedPeer.peerId) {
                              selectChatTab(activeChannel, activeChannel === '#Main' ? 'main' : 'channel');
                            } else {
                              openPrivateChat(selectedPeer.peerId, selectedPeer.nickname);
                            }
                          }}
                          className="h-8 rounded text-xs font-semibold cursor-pointer"
                          style={{
                            background:
                              privateTargetId !== selectedPeer.peerId
                                ? palette.accent
                                : palette.bgControl,
                            color:
                              privateTargetId !== selectedPeer.peerId
                                ? palette.accentFg
                                : palette.textPrimary,
                            border: `1px solid ${palette.borderSubtle}`,
                          }}
                        >
                          {privateTargetId === selectedPeer.peerId
                            ? 'Cerrar chat privado'
                            : 'Abrir chat privado'}
                        </button>
                        <div className="flex gap-1.5">
                          <button
                            type="button"
                            onClick={() => handlePinPeer(selectedPeer.peerId)}
                            className="flex-1 h-8 rounded text-xs font-medium cursor-pointer"
                            style={{
                              background: palette.bgControl,
                              color: palette.textPrimary,
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            Fijar TOFU
                          </button>
                          <button
                            type="button"
                            onClick={() => handleBlockPeer(selectedPeer.peerId)}
                            className="flex-1 h-8 rounded text-xs font-medium cursor-pointer"
                            style={{
                              background: palette.bgControl,
                              color: palette.textPrimary,
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            Bloquear
                          </button>
                        </div>
                        <div className="flex gap-1.5">
                          <button
                            type="button"
                            onClick={() => startVoiceCall(selectedPeer.peerId, selectedPeer.nickname)}
                            className="flex-1 h-8 rounded text-xs font-semibold flex items-center justify-center gap-1 cursor-pointer"
                            style={{
                              background: palette.bgControl,
                              color: '#22C55E',
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            <Phone className="w-3.5 h-3.5" />
                            <span>Llamar P2P</span>
                          </button>
                          <button
                            type="button"
                            onClick={() => toggleSimulatedPeerOffline(selectedPeer.peerId)}
                            className="flex-1 h-8 rounded text-xs font-medium flex items-center justify-center gap-1 cursor-pointer"
                            style={{
                              background: offlinePeerIds.includes(selectedPeer.peerId)
                                ? palette.warningBg
                                : palette.bgControl,
                              color: offlinePeerIds.includes(selectedPeer.peerId)
                                ? '#F59E0B'
                                : palette.textPrimary,
                              border: `1px solid ${palette.borderSubtle}`,
                            }}
                          >
                            <WifiOff className="w-3.5 h-3.5" />
                            <span>
                              {offlinePeerIds.includes(selectedPeer.peerId) ? 'Reconectar' : 'Simular offline'}
                            </span>
                          </button>
                        </div>
                      </div>
                    </div>
                  )}

                  {/* Tarjeta Nodo Local */}
                  <div
                    className="p-3 rounded-lg flex flex-col gap-2"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <div className="flex items-center gap-1.5">
                      <ShieldCheck className="w-4 h-4 shrink-0" style={{ color: palette.accent }} />
                      <span
                        className="text-xs font-bold truncate flex-1"
                        style={{ color: palette.textPrimary }}
                      >
                        Tu nodo local ({settings.nickname})
                      </span>
                      <button
                        type="button"
                        onClick={() => showNotice('PeerId copiado al portapapeles.')}
                        className="w-6.5 h-6.5 rounded flex items-center justify-center cursor-pointer"
                        style={{ color: palette.textPrimary }}
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                    </div>
                    <div className="text-xs" style={{ color: palette.textSecondary }}>
                      Perfil: nodo2 · Puerto QUIC: {settings.quicPort}
                    </div>
                    <div className="text-[11px] break-all" style={{ color: palette.textMuted }}>
                      PeerId: dbc1f23527498f45
                    </div>
                  </div>
                </div>
              ) : (
                <div className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden flex flex-col gap-2 w-full">
                  {transfers.length > 0 && (
                    <div className="flex items-center justify-between gap-2 w-full min-w-0">
                      <div className="flex items-center gap-1.5 min-w-0">
                        <span
                          className="text-[11px] font-semibold truncate"
                          style={{ color: palette.textMuted }}
                        >
                          Recibidos y enviados
                        </span>
                        <span
                          className="min-w-[18px] h-4 px-1.5 rounded-full text-[10px] font-bold inline-flex items-center justify-center leading-none shrink-0"
                          style={{
                            background: palette.bgSurface,
                            color: palette.textSecondary,
                            border: `1px solid ${palette.borderSubtle}`,
                          }}
                        >
                          {transfers.length}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          setTransfers((prev) => prev.filter((x) => x.isActive));
                          showNotice('Transferencias finalizadas limpiadas.');
                        }}
                        className="h-7 px-2.5 rounded text-xs font-medium cursor-pointer shrink-0"
                        style={{
                          background: palette.bgControl,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        Limpiar
                      </button>
                    </div>
                  )}
                  {transfers.length === 0 ? (
                    <div
                      className="w-full p-4 rounded-lg text-center flex flex-col items-center gap-2"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <ArrowLeftRight className="w-7 h-7" style={{ color: palette.textMuted }} />
                      <div className="text-[13px] font-semibold" style={{ color: palette.textPrimary }}>
                        Sin transferencias
                      </div>
                      <div className="text-xs" style={{ color: palette.textSecondary }}>
                        Arrastra archivos sobre la ventana o usa el botón de clip en el chat para enviar archivos, imágenes o carpetas.
                      </div>
                    </div>
                  ) : (
                    transfers.map((tr) => {
                      const canOpen = !tr.isActive && !tr.pendingDecision;
                      return (
                        <div
                          key={tr.transferId}
                          onClick={() => {
                            if (canOpen) {
                              openSimulatedPath(tr.title, tr.savedPath, Boolean(tr.isFolder));
                            }
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            setContextTransfer({ tr, x: e.clientX, y: e.clientY });
                          }}
                          className={`w-full min-w-0 p-3 rounded-lg flex flex-col gap-2 transition ${
                            canOpen ? 'cursor-pointer hover:opacity-95' : ''
                          }`}
                          style={{
                            background: palette.bgSurface,
                            border: `1px solid ${
                              tr.pendingDecision ? palette.accent : palette.borderSubtle
                            }`,
                          }}
                        >
                          <div className="flex items-start gap-2 min-w-0">
                            {tr.isFolder ? (
                              <Folder
                                className="w-4 h-4 shrink-0 mt-0.5"
                                style={{ color: palette.accent }}
                              />
                            ) : (
                              <FileText
                                className="w-4 h-4 shrink-0 mt-0.5"
                                style={{ color: palette.accent }}
                              />
                            )}
                            <div className="min-w-0 flex-1">
                              <div
                                className="text-[13px] font-semibold break-words"
                                style={{ color: palette.textPrimary }}
                              >
                                {tr.title}
                              </div>
                              <div
                                className="text-[11px] break-words"
                                style={{ color: palette.textSecondary }}
                              >
                                {tr.statusText}
                              </div>
                            </div>
                            <span
                              className="text-xs font-bold shrink-0"
                              style={{ color: palette.textPrimary }}
                            >
                              {tr.progressPercent}%
                            </span>
                            {!tr.isActive && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setTransfers((prev) =>
                                    prev.filter((x) => x.transferId !== tr.transferId),
                                  );
                                }}
                                className="w-6 h-6 rounded flex items-center justify-center cursor-pointer shrink-0"
                                style={{ color: palette.textSecondary }}
                                title="Quitar de la lista"
                              >
                                <X className="w-3.5 h-3.5" />
                              </button>
                            )}
                          </div>

                          <div
                            className="h-1.5 rounded-full overflow-hidden w-full"
                            style={{ background: palette.bgBase }}
                          >
                            <div
                              className="h-full rounded-full transition-all"
                              style={{
                                width: `${Math.max(0, Math.min(100, tr.progressPercent))}%`,
                                background: tr.isPaused ? '#F59E0B' : palette.accent,
                              }}
                            />
                          </div>

                          {canOpen && (
                            <div className="flex items-center gap-1.5 w-full min-w-0">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  openSimulatedPath(tr.title, tr.savedPath, Boolean(tr.isFolder));
                                }}
                                className="flex-1 h-7 px-2 rounded text-xs font-semibold cursor-pointer truncate"
                                style={{
                                  background: palette.bgControl,
                                  color: palette.accent,
                                  border: `1px solid ${palette.borderSubtle}`,
                                }}
                              >
                                {tr.isFolder ? 'Abrir carpeta' : 'Abrir'}
                              </button>
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  revealSimulatedPath(tr.title, tr.savedPath);
                                }}
                                className="flex-1 h-7 px-2 rounded text-xs font-medium cursor-pointer flex items-center justify-center gap-1 truncate"
                                style={{
                                  background: palette.bgControl,
                                  color: palette.textPrimary,
                                  border: `1px solid ${palette.borderSubtle}`,
                                }}
                              >
                                <FolderOpen className="w-3 h-3 shrink-0" />
                                <span className="truncate">Ubicación</span>
                              </button>
                            </div>
                          )}

                          {(tr.pendingDecision || tr.isActive) && (
                            <div className="flex gap-1.5 w-full min-w-0">
                              {tr.pendingDecision && (
                                <>
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      setTransfers((prev) =>
                                        prev.map((x) =>
                                          x.transferId === tr.transferId
                                            ? {
                                                ...x,
                                                pendingDecision: false,
                                                isActive: true,
                                                progressPercent: 12,
                                                statusText: 'Recibiendo · 12%',
                                              }
                                            : x,
                                        ),
                                      );
                                    }}
                                    className="flex-1 h-7 rounded text-xs font-semibold cursor-pointer"
                                    style={{ background: palette.accent, color: palette.accentFg }}
                                  >
                                    Aceptar
                                  </button>
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      setTransfers((prev) =>
                                        prev.filter((x) => x.transferId !== tr.transferId),
                                      );
                                    }}
                                    className="flex-1 h-7 rounded text-xs font-medium cursor-pointer"
                                    style={{
                                      background: palette.bgControl,
                                      color: palette.textPrimary,
                                      border: `1px solid ${palette.borderSubtle}`,
                                    }}
                                  >
                                    Rechazar
                                  </button>
                                </>
                              )}
                              {tr.isActive && (
                                <>
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      setTransfers((prev) =>
                                        prev.map((x) =>
                                          x.transferId === tr.transferId
                                            ? {
                                                ...x,
                                                isPaused: !x.isPaused,
                                                statusText: !x.isPaused
                                                  ? 'Pausado por usuario'
                                                  : `Transfiriendo · ${x.progressPercent}%`,
                                              }
                                            : x,
                                        ),
                                      );
                                    }}
                                    className="flex-1 h-7 rounded text-xs font-medium cursor-pointer"
                                    style={{
                                      background: palette.bgControl,
                                      color: palette.textPrimary,
                                      border: `1px solid ${palette.borderSubtle}`,
                                    }}
                                  >
                                    {tr.isPaused ? 'Reanudar' : 'Pausar'}
                                  </button>
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      setTransfers((prev) =>
                                        prev.filter((x) => x.transferId !== tr.transferId),
                                      );
                                    }}
                                    className="flex-1 h-7 rounded text-xs font-medium cursor-pointer"
                                    style={{
                                      background: palette.bgControl,
                                      color: palette.textPrimary,
                                      border: `1px solid ${palette.borderSubtle}`,
                                    }}
                                  >
                                    Cancelar
                                  </button>
                                </>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              )}

              {detailsTab === 2 && (
                <div className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-3">
                  {/* Portapapeles compartido LAN (TOFU) */}
                  <div
                    className="p-3 rounded-lg flex flex-col gap-2"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <div className="flex items-center gap-1.5">
                      <Clipboard className="w-4 h-4 shrink-0" style={{ color: palette.channelAccent }} />
                      <span className="text-xs font-bold flex-1 truncate" style={{ color: palette.textPrimary }}>
                        Portapapeles LAN (TOFU)
                      </span>
                    </div>
                    <div className="text-[11px]" style={{ color: palette.textSecondary }}>
                      {settings.enableSharedClipboard
                        ? 'Comparte texto del portapapeles únicamente con pares verificados.'
                        : 'Portapapeles compartido desactivado en Configuración.'}
                    </div>
                    <button
                      type="button"
                      disabled={!settings.enableSharedClipboard}
                      onClick={handleShareClipboard}
                      className="h-8 px-3 rounded text-xs font-semibold cursor-pointer disabled:opacity-45"
                      style={{ background: palette.accentSolid, color: palette.accentFg }}
                    >
                      Enviar mi portapapeles
                    </button>
                    {sharedClipboard && (
                      <div
                        className="p-2 rounded-md flex flex-col gap-1.5"
                        style={{
                          background: palette.bgBase,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        <div className="text-[10px] font-bold" style={{ color: palette.accent }}>
                          Recibido de {sharedClipboard.sender}
                        </div>
                        <div className="text-xs break-words" style={{ color: palette.textPrimary }}>
                          {sharedClipboard.text}
                        </div>
                        <button
                          type="button"
                          onClick={() => {
                            navigator.clipboard?.writeText(sharedClipboard.text).catch(() => {});
                            showNotice('Portapapeles recibido copiado.');
                          }}
                          className="h-7 px-2.5 rounded text-[11px] font-semibold cursor-pointer"
                          style={{
                            background: palette.bgControl,
                            color: palette.textPrimary,
                            border: `1px solid ${palette.borderSubtle}`,
                          }}
                        >
                          Copiar recibido
                        </button>
                      </div>
                    )}
                  </div>

                  {/* Buzón compartido LAN */}
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-bold" style={{ color: palette.textMuted }}>
                      Buzón compartido ({dropzoneItems.length})
                    </span>
                    <button
                      type="button"
                      disabled={!settings.enableSharedDropzone}
                      onClick={handleAddDropzoneItem}
                      className="h-7 px-2.5 rounded text-[11px] font-semibold flex items-center gap-1 cursor-pointer disabled:opacity-45"
                      style={{
                        background: palette.bgControl,
                        color: palette.accent,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <Upload className="w-3 h-3" />
                      <span>+ Compartir archivo</span>
                    </button>
                  </div>

                  {dropzoneItems.length === 0 ? (
                    <div
                      className="p-4 rounded-lg text-center text-xs"
                      style={{
                        background: palette.bgSurface,
                        color: palette.textSecondary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      No hay archivos publicados en el buzón LAN todavía.
                    </div>
                  ) : (
                    dropzoneItems.map((dz) => (
                      <div
                        key={dz.itemId}
                        className="p-2.5 rounded-lg flex flex-col gap-1.5"
                        style={{
                          background: palette.bgSurface,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        <div className="flex items-start gap-2">
                          <FileText className="w-4 h-4 shrink-0 mt-0.5" style={{ color: palette.accent }} />
                          <div className="min-w-0 flex-1">
                            <div className="text-xs font-bold truncate" style={{ color: palette.textPrimary }}>
                              {dz.title}
                            </div>
                            <div className="text-[11px]" style={{ color: palette.textSecondary }}>
                              {dz.ownerNick} · {dz.sizeText} · BLAKE3 {dz.shaHint}
                            </div>
                          </div>
                        </div>
                        <div className="flex gap-1.5">
                          {!dz.isOwn ? (
                            <button
                              type="button"
                              onClick={() => {
                                simulateSendFile(dz.title, dz.sizeText);
                                setDetailsTab(1);
                                showNotice(`Descargando "${dz.title}" desde ${dz.ownerNick}...`);
                              }}
                              className="flex-1 h-7 rounded text-[11px] font-semibold flex items-center justify-center gap-1 cursor-pointer"
                              style={{ background: palette.accentSolid, color: palette.accentFg }}
                            >
                              <Download className="w-3 h-3" />
                              <span>Descargar</span>
                            </button>
                          ) : (
                            <button
                              type="button"
                              onClick={() => {
                                setDropzoneItems((prev) => prev.filter((x) => x.itemId !== dz.itemId));
                                showNotice('Archivo retirado del buzón compartido.');
                              }}
                              className="flex-1 h-7 rounded text-[11px] font-medium flex items-center justify-center gap-1 cursor-pointer"
                              style={{
                                background: palette.bgControl,
                                color: palette.dangerFg,
                                border: `1px solid ${palette.borderSubtle}`,
                              }}
                            >
                              <Trash2 className="w-3 h-3" />
                              <span>Retirar</span>
                            </button>
                          )}
                        </div>
                      </div>
                    ))
                  )}
                </div>
              )}
            </aside>
          )}

          {/* Menú Contextual Flotante (Peers) */}
          {contextPeer && (
            <div
              className="fixed inset-0 z-40"
              onClick={() => setContextPeer(null)}
            >
              <div
                onClick={(e) => e.stopPropagation()}
                className="absolute w-56 p-2 rounded-lg flex flex-col gap-1 shadow-xl"
                style={{
                  left: `${Math.min(windowSize.width - 236, effectiveShowSidebar ? (windowSize.width < 940 ? 212 : 240) : 16)}px`,
                  top: `${Math.max(56, Math.min(windowSize.height - 220, contextPeer.y - 20))}px`,
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgBase,
                  backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                }}
              >
                <div
                  className="px-2 py-1 text-[11px] font-bold truncate"
                  style={{ color: palette.textMuted }}
                >
                  {contextPeer.nick}
                </div>
                <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                <button
                  type="button"
                  onClick={() => {
                    if (privateTargetId === contextPeer.id) {
                      selectChatTab(activeChannel, activeChannel === '#Main' ? 'main' : 'channel');
                    } else {
                      openPrivateChat(contextPeer.id, contextPeer.nick);
                    }
                    setContextPeer(null);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                  style={{ color: palette.textPrimary }}
                >
                  <MessageSquare className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                  <span>
                    {privateTargetId === contextPeer.id
                      ? 'Salir de privado'
                      : 'Chat privado 1 a 1'}
                  </span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setSelectedPeerId(contextPeer.id);
                    setDetailsTab(0);
                    if (windowSize.width < 960) {
                      setDetailsForcedOpen(true);
                    } else {
                      setUserHidDetails(false);
                    }
                    setContextPeer(null);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                  style={{ color: palette.textPrimary }}
                >
                  <Info className="w-3.5 h-3.5" />
                  <span>Ver detalles / Huella</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    handlePinPeer(contextPeer.id);
                    setContextPeer(null);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                  style={{ color: palette.textPrimary }}
                >
                  <ShieldCheck className="w-3.5 h-3.5 text-emerald-500" />
                  <span>Fijar huella TOFU</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    handleBlockPeer(contextPeer.id);
                    setContextPeer(null);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                  style={{ color: palette.dangerFg }}
                >
                  <Ban className="w-3.5 h-3.5" />
                  <span>Bloquear contacto</span>
                </button>
              </div>
            </div>
          )}

          {/* Menú Contextual Flotante (Transferencias) */}
          {contextTransfer && (
            <div
              className="fixed inset-0 z-40"
              onClick={() => setContextTransfer(null)}
            >
              <div
                onClick={(e) => e.stopPropagation()}
                className="absolute w-56 p-1.5 rounded-lg flex flex-col gap-0.5 shadow-xl"
                style={{
                  left: `${Math.max(12, Math.min(windowSize.width - 236, contextTransfer.x))}px`,
                  top: `${Math.max(50, Math.min(windowSize.height - 190, contextTransfer.y))}px`,
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgBase,
                  backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                }}
              >
                <div
                  className="px-2 py-1 text-[11px] font-bold truncate"
                  style={{ color: palette.textMuted }}
                >
                  {contextTransfer.tr.title}
                </div>
                <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                {!contextTransfer.tr.isActive && !contextTransfer.tr.pendingDecision && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        openSimulatedPath(
                          contextTransfer.tr.title,
                          contextTransfer.tr.savedPath,
                          Boolean(contextTransfer.tr.isFolder),
                        );
                        setContextTransfer(null);
                      }}
                      className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                      style={{ color: palette.textPrimary }}
                    >
                      {contextTransfer.tr.isFolder ? (
                        <Folder className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                      ) : (
                        <FileText className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                      )}
                      <span>
                        {contextTransfer.tr.isFolder ? 'Abrir carpeta' : 'Abrir archivo'}
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        revealSimulatedPath(
                          contextTransfer.tr.title,
                          contextTransfer.tr.savedPath,
                        );
                        setContextTransfer(null);
                      }}
                      className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                      style={{ color: palette.textPrimary }}
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      <span>Abrir ubicación</span>
                    </button>
                  </>
                )}
                {!contextTransfer.tr.isActive && (
                  <button
                    type="button"
                    onClick={() => {
                      setTransfers((prev) =>
                        prev.filter((x) => x.transferId !== contextTransfer.tr.transferId),
                      );
                      setContextTransfer(null);
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.dangerFg }}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Quitar de la lista</span>
                  </button>
                )}
              </div>
            </div>
          )}

          {/* Menú Contextual Flotante (Mensajes de Chat) */}
          {contextMessage && (
            <div
              className="fixed inset-0 z-40"
              onClick={() => setContextMessage(null)}
            >
              <div
                onClick={(e) => e.stopPropagation()}
                className="absolute w-52 p-1.5 rounded-lg flex flex-col gap-0.5 shadow-xl"
                style={{
                  left: `${Math.max(12, Math.min(windowSize.width - 220, contextMessage.x))}px`,
                  top: `${Math.max(50, Math.min(windowSize.height - 280, contextMessage.y))}px`,
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgBase,
                  backdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(18px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                }}
              >
                <div
                  className="px-2 py-1 text-[11px] font-bold truncate"
                  style={{ color: palette.textMuted }}
                >
                  {contextMessage.msg.sender}
                </div>
                <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                {!contextMessage.msg.isDeleted && contextMessage.msg.msgId > 0 && (
                  <div className="flex items-center justify-between px-1 py-1 gap-0.5">
                    {QUICK_REACTIONS.map((em) => (
                      <button
                        key={em}
                        type="button"
                        onClick={() => {
                          handleToggleReaction(contextMessage.msg.msgId, em);
                          setContextMessage(null);
                        }}
                        className="w-7 h-7 rounded flex items-center justify-center text-sm cursor-pointer hover:bg-black/5 dark:hover:bg-white/10"
                      >
                        {em}
                      </button>
                    ))}
                  </div>
                )}
                {!contextMessage.msg.isDeleted && contextMessage.msg.msgId > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      handleTogglePin(contextMessage.msg.msgId);
                      setContextMessage(null);
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.textPrimary }}
                  >
                    <Pin className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                    <span>{contextMessage.msg.isPinned ? 'Desfijar mensaje' : 'Fijar mensaje'}</span>
                  </button>
                )}
                {!contextMessage.msg.isDeleted && contextMessage.msg.msgId > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      const m = contextMessage.msg;
                      setReplyTo({
                        id: m.msgId,
                        sender: m.sender,
                        preview:
                          m.text ||
                          m.folderTitle ||
                          m.fileTitle ||
                          m.audioTitle ||
                          m.poll?.question ||
                          m.linkUrl ||
                          'Imagen',
                      });
                      setContextMessage(null);
                      composerRef.current?.focus();
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.textPrimary }}
                  >
                    <Reply className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                    <span>Responder</span>
                  </button>
                )}
                {!contextMessage.msg.isDeleted && (
                  <button
                    type="button"
                    onClick={() => {
                      handleCopyMessage(contextMessage.msg);
                      setContextMessage(null);
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.textPrimary }}
                  >
                    <Copy className="w-3.5 h-3.5" />
                    <span>Copiar</span>
                  </button>
                )}
                {!contextMessage.msg.isDeleted && (
                  <button
                    type="button"
                    onClick={() => {
                      setForwardItems([contextMessage.msg]);
                      setContextMessage(null);
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.textPrimary }}
                  >
                    <Forward className="w-3.5 h-3.5" />
                    <span>Reenviar</span>
                  </button>
                )}
                {contextMessage.msg.msgId > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      toggleSelectMessage(contextMessage.msg.msgId);
                      setContextMessage(null);
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                    style={{ color: palette.textPrimary }}
                  >
                    <Check className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                    <span>
                      {selectedMsgIds.includes(contextMessage.msg.msgId)
                        ? 'Deseleccionar'
                        : 'Seleccionar mensaje'}
                    </span>
                  </button>
                )}
                {!contextMessage.msg.isDeleted &&
                  (contextMessage.msg.savedPath ||
                    contextMessage.msg.folderTitle ||
                    contextMessage.msg.fileTitle ||
                    contextMessage.msg.imageUrl ||
                    contextMessage.msg.audioTitle) && (
                    <button
                      type="button"
                      onClick={() => {
                        revealSimulatedPath(
                          contextMessage.msg.folderTitle ||
                            contextMessage.msg.fileTitle ||
                            contextMessage.msg.audioTitle ||
                            'Archivo',
                          contextMessage.msg.savedPath,
                        );
                        setContextMessage(null);
                      }}
                      className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                      style={{ color: palette.textPrimary }}
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      <span>Abrir ubicación</span>
                    </button>
                  )}
                {!contextMessage.msg.isDeleted &&
                  contextMessage.msg.isOwn &&
                  !contextMessage.msg.imageUrl &&
                  !contextMessage.msg.folderTitle &&
                  !contextMessage.msg.fileTitle &&
                  !contextMessage.msg.audioTitle &&
                  Boolean(contextMessage.msg.text) && (
                    <button
                      type="button"
                      onClick={() => {
                        const m = contextMessage.msg;
                        setReplyTo(null);
                        setEditingMsg({ id: m.msgId, original: m.text });
                        setDraftText(m.text);
                        setContextMessage(null);
                        composerRef.current?.focus();
                      }}
                      className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                      style={{ color: palette.textPrimary }}
                    >
                      <Pencil className="w-3.5 h-3.5" />
                      <span>Editar</span>
                    </button>
                  )}
                <button
                  type="button"
                  onClick={() => {
                    handleDeleteMessage(contextMessage.msg);
                    setContextMessage(null);
                  }}
                  className="h-8 px-2 rounded flex items-center gap-2 text-xs cursor-pointer hover:opacity-90"
                  style={{ color: palette.dangerFg }}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Eliminar</span>
                </button>
              </div>
            </div>
          )}

          {/* Modal Reenviar Mensaje(s) */}
          {forwardItems && forwardItems.length > 0 && (
            <div
              className="fixed inset-0 z-50 flex items-center justify-center p-4"
              style={{ background: 'rgba(0,0,0,0.55)' }}
              onClick={() => setForwardItems(null)}
            >
              <div
                onClick={(e) => e.stopPropagation()}
                className="w-full max-w-sm rounded-xl p-4 flex flex-col gap-3 shadow-2xl"
                style={{
                  background: activeSettings.glassEffect ? palette.glassBase : palette.bgBase,
                  backdropFilter: activeSettings.glassEffect ? 'blur(22px)' : 'none',
                  WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(22px)' : 'none',
                  border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
                  maxHeight: '80vh',
                }}
              >
                <div className="flex items-center gap-2">
                  <Forward className="w-4 h-4" style={{ color: palette.accent }} />
                  <span className="text-sm font-bold flex-1" style={{ color: palette.textPrimary }}>
                    {forwardItems.length === 1
                      ? 'Reenviar mensaje'
                      : `Reenviar ${forwardItems.length} mensajes`}
                  </span>
                  <button
                    type="button"
                    onClick={() => setForwardItems(null)}
                    className="w-7 h-7 rounded flex items-center justify-center cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>

                <div
                  className="p-2.5 rounded-lg text-xs flex flex-col gap-0.5"
                  style={{
                    background: palette.bgSurface,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <div className="font-bold" style={{ color: palette.accent }}>
                    {forwardItems.length === 1
                      ? `De: ${forwardItems[0].sender}`
                      : `Selección múltiple (${forwardItems.length})`}
                  </div>
                  <div className="break-words" style={{ color: palette.textSecondary }}>
                    {forwardItems.length === 1
                      ? forwardItems[0].folderTitle
                        ? `Carpeta: ${forwardItems[0].folderTitle}`
                        : forwardItems[0].fileTitle
                          ? `Archivo: ${forwardItems[0].fileTitle}`
                          : forwardItems[0].audioTitle
                            ? `Audio: ${forwardItems[0].audioTitle}`
                            : forwardItems[0].imageUrl
                              ? 'Imagen adjunta'
                              : forwardItems[0].text || forwardItems[0].linkUrl || 'Mensaje'
                      : `${forwardItems.length} elemento(s) listo(s) para reenviar con sus archivos adjuntos.`}
                  </div>
                </div>

                <div className="text-[11px] font-bold" style={{ color: palette.textMuted }}>
                  Selecciona el canal o usuario destino:
                </div>

                <div className="flex-1 overflow-y-auto flex flex-col gap-1.5">
                  {channels.map((ch) => (
                    <button
                      key={ch}
                      type="button"
                      onClick={() =>
                        handleForwardTo(ch === '#Main' ? 'main' : 'channel', ch, ch)
                      }
                      className="h-9 px-3 rounded-lg flex items-center gap-2 text-xs font-semibold cursor-pointer transition"
                      style={{
                        background: palette.bgSurface,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <Hash className="w-3.5 h-3.5" style={{ color: palette.channelAccent }} />
                      <span className="flex-1 text-left">{ch}</span>
                      <span style={{ color: palette.accent }}>Enviar</span>
                    </button>
                  ))}
                  {peers.map((peer) => (
                    <button
                      key={peer.peerId}
                      type="button"
                      onClick={() => handleForwardTo('private', peer.peerId, peer.nickname)}
                      className="h-9 px-3 rounded-lg flex items-center gap-2 text-xs font-semibold cursor-pointer transition"
                      style={{
                        background: palette.bgSurface,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <Lock className="w-3.5 h-3.5" style={{ color: palette.privateAccent }} />
                      <span className="flex-1 text-left">Privado · {peer.nickname}</span>
                      <span style={{ color: palette.accent }}>Enviar</span>
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}
        </div>
      ) : (
        /* VISTA DE CONFIGURACIÓN COMPLETA FLUENT 2 + EXPRESSIVE */
        <div
          className="flex-1 min-h-0 p-5 flex flex-col gap-4 overflow-hidden"
          style={{ background: palette.bgBase }}
        >
          <div className="flex items-center gap-3 shrink-0">
            <button
              type="button"
              onClick={() => setShowSettings(false)}
              className="w-8.5 h-8.5 rounded-lg flex items-center justify-center cursor-pointer transition"
              style={{
                color: palette.textPrimary,
                background: palette.surfaceLow,
                border: `1px solid ${palette.borderSubtle}`,
              }}
            >
              <ArrowLeft className="w-4.5 h-4.5" />
            </button>
            <div className="flex-1 min-w-0">
              <div
                className="text-lg font-bold truncate"
                style={{ color: palette.textPrimary }}
              >
                Configuración de LanEco
              </div>
              <div
                className="text-xs truncate"
                style={{ color: palette.textSecondary }}
              >
                Perfil: nodo2 · Portable (junto al ejecutable) (E:\LanEco\data\profiles\nodo2)
              </div>
            </div>
            <button
              type="button"
              onClick={() => setShowSettings(false)}
              className="h-8.5 px-3.5 rounded-lg text-xs font-medium cursor-pointer"
              style={{
                background: palette.bgControl,
                color: palette.textPrimary,
                border: `1px solid ${palette.borderSubtle}`,
              }}
            >
              Volver al chat
            </button>
            <button
              type="button"
              onClick={() => {
                setSettings(draftSettings);
                setShowSettings(false);
                showNotice('Configuración guardada.');
              }}
              className="h-8.5 px-4 rounded-lg text-xs font-semibold cursor-pointer"
              style={{
                background: palette.accentSolid,
                color: palette.accentFg,
              }}
            >
              Guardar cambios
            </button>
          </div>

          {/* Fluent 2 Tab Strip + Tarjetas Agrupadas */}
          <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
            <div
              className="p-1.5 rounded-xl flex items-center gap-1.5 overflow-x-auto shrink-0"
              style={{
                background: palette.surfaceLow,
                border: `1px solid ${palette.borderSubtle}`,
              }}
            >
              {SETTINGS_TABS.map((tab, idx) => {
                const active = settingsTab === idx;
                const TabIcon =
                  tab.icon === 'user'
                    ? User
                    : tab.icon === 'wifi'
                      ? Wifi
                      : tab.icon === 'bell'
                        ? Bell
                        : tab.icon === 'shield'
                          ? ShieldCheck
                          : Palette;
                return (
                  <button
                    key={tab.title}
                    type="button"
                    onClick={() => setSettingsTab(idx)}
                    className="h-8.5 px-3.5 rounded-lg text-xs font-semibold whitespace-nowrap cursor-pointer flex items-center gap-2 transition"
                    style={{
                      background: active ? palette.surfaceHigh : 'transparent',
                      color: active ? palette.accent : palette.textSecondary,
                      border: `1px solid ${active ? palette.borderSubtle : 'transparent'}`,
                    }}
                  >
                    <TabIcon className="w-3.5 h-3.5 shrink-0" />
                    <span>{tab.title}</span>
                  </button>
                );
              })}
            </div>

            <div className="flex-1 min-h-0 overflow-y-auto pr-1 flex flex-col gap-4">
              {settingsTab === 0 && (
                <>
                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    IDENTIDAD Y PERFIL
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                    <SettingRow label="Nickname:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                      <input
                        type="text"
                        value={draftSettings.nickname}
                        onChange={(e) =>
                          setDraftSettings((s) => ({ ...s, nickname: e.target.value }))
                        }
                        className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                        style={{
                          background: palette.bgInput,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      />
                    </SettingRow>
                  <SettingRow
                    label="Foto de perfil:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <div
                      className="w-10 h-10 rounded-full flex items-center justify-center overflow-hidden shrink-0"
                      style={{ background: palette.accentSolid, color: palette.accentFg }}
                    >
                      {settings.avatarUrl ? (
                        <img
                          src={settings.avatarUrl}
                          alt="Avatar"
                          className="w-full h-full object-cover"
                        />
                      ) : (
                        <User className="w-4.5 h-4.5" />
                      )}
                    </div>
                    <button
                      type="button"
                      onClick={() => fileInputRef.current?.click()}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Cambiar foto...
                    </button>
                    {settings.avatarUrl && (
                      <button
                        type="button"
                        onClick={handleClearAvatar}
                        className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer"
                        style={{
                          background: palette.bgControl,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        Quitar
                      </button>
                    )}
                  </SettingRow>
                  <SettingRow
                    label="Idioma / Language:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <select
                      value={draftSettings.languageIndex}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          languageIndex: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Español</option>
                      <option value={1}>English</option>
                    </select>
                  </SettingRow>
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    INICIO E INTEGRACIÓN CON WINDOWS
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <FluentCheckbox
                    checked={draftSettings.launchStartup}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, launchStartup: v }))}
                    label="Iniciar con Windows (HKCU)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.startMinimized}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, startMinimized: v }))}
                    label="Iniciar minimizado en bandeja"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.closeToTray}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, closeToTray: v }))}
                    label="Cerrar a la bandeja (no salir con X)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.checkFirewall}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, checkFirewall: v }))}
                    label="Comprobar regla de Firewall al iniciar"
                    palette={palette}
                  />
                  <SettingRow
                    label="Atajo global (Hotkey):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.globalHotkey}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, globalHotkey: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <SettingRow
                    label="Tecla Push-to-Talk (PTT):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.pttHotkey}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, pttHotkey: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    IDENTIFICADOR Y DIAGNÓSTICO
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <div className="flex items-center gap-2.5">
                    <span className="text-xs flex-1 break-all font-mono" style={{ color: palette.textMuted }}>
                      PeerId público: dbc1f23527498f45a09d2c8819e4b30199f2c771
                    </span>
                    <button
                      type="button"
                      onClick={() => showNotice('PeerId público copiado.')}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Copiar PeerId
                    </button>
                  </div>
                  <div className="h-[1px]" style={{ background: palette.divider }} />
                  <div className="flex items-center gap-2.5 flex-wrap">
                    <span className="text-xs flex-1 break-all" style={{ color: palette.textMuted }}>
                      Log de depuración (errores desarrollo): E:\LanEco\data\profiles\nodo2\logs\laneco-debug.log
                    </span>
                    <button
                      type="button"
                      onClick={() => setShowDebugLogModal(true)}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Abrir log
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        const blob = new Blob([debugLogs.join('\n') + '\n'], {
                          type: 'text/plain;charset=utf-8',
                        });
                        const url = URL.createObjectURL(blob);
                        const a = document.createElement('a');
                        a.href = url;
                        a.download = 'laneco-debug.log';
                        a.click();
                        URL.revokeObjectURL(url);
                        showNotice('Log de depuración exportado (laneco-debug.log).');
                      }}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Exportar log...
                    </button>
                  </div>
                  </div>
                </>
              )}

              {settingsTab === 1 && (
                <>
                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    PUERTOS Y PROTOCOLOS DE DESCUBRIMIENTO
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <SettingRow label="Puerto QUIC/UDP:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <input
                      type="text"
                      value={draftSettings.quicPort}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, quicPort: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <SettingRow
                    label="Puerto descubrimiento UDP:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.discoveryPort}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, discoveryPort: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <FluentCheckbox
                    checked={draftSettings.enableMdns}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableMdns: v }))}
                    label="Habilitar mDNS (DNS-SD)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.enableMulticast}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableMulticast: v }))}
                    label="Habilitar UDP Multicast"
                    palette={palette}
                  />
                  <SettingRow label="Grupo Multicast:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <input
                      type="text"
                      value={draftSettings.multicastGroup}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, multicastGroup: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <FluentCheckbox
                    checked={draftSettings.enableBroadcast}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableBroadcast: v }))}
                    label="Broadcast fallback"
                    palette={palette}
                  />
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    INTERFAZ DE RED Y PARES
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <SettingRow
                    label="Interfaz preferida (NIC):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <select
                      value={draftSettings.preferredNic}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, preferredNic: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value="">Automática (Predeterminada)</option>
                      <option value="Ethernet (192.168.1.15)">Ethernet (192.168.1.15)</option>
                      <option value="Ethernet 2 (10.32.3.2)">Ethernet 2 (10.32.3.2)</option>
                      <option value="ZeroTier (10.147.20.9)">ZeroTier (10.147.20.9)</option>
                    </select>
                  </SettingRow>
                  <div className="text-xs" style={{ color: palette.textMuted }}>
                    NICs detectadas: Ethernet (192.168.1.15), ZeroTier (10.147.20.9)
                  </div>
                  <SettingRow
                    label="Pares estáticos (IP:Puerto):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.staticPeersCsv}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, staticPeersCsv: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  </div>
                </>
              )}

              {settingsTab === 2 && (
                <>
                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    ALERTAS NATIVAS DE WINDOWS
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <FluentCheckbox
                    checked={draftSettings.enableToast}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableToast: v }))}
                    label="Notificaciones Toast de Windows 10/11 (identidad LanEco)"
                    palette={palette}
                  />
                  <SettingRow
                    label="Nombre de app en Windows:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.toastAppName}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, toastAppName: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                    <button
                      type="button"
                      onClick={() =>
                        triggerWindowsToastPreview(
                          draftSettings.toastAppName,
                          `${draftSettings.toastAppName || 'LanEco'} · Prueba de notificación`,
                          draftSettings.toastShowPreview
                            ? 'William: Hola! Ya quedó listo el canal general P2P.'
                            : 'Nuevo mensaje recibido',
                        )
                      }
                      className="h-8.5 px-3.5 rounded-lg text-xs font-semibold cursor-pointer shrink-0"
                      style={{ background: palette.accentSolid, color: palette.accentFg }}
                    >
                      Probar notificación
                    </button>
                  </SettingRow>
                  <FluentCheckbox
                    checked={draftSettings.toastShowPreview}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, toastShowPreview: v }))}
                    label="Mostrar vista previa del mensaje en la alerta"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.toastShowChannel}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, toastShowChannel: v }))}
                    label="Mostrar nombre del canal (#canal) en la alerta"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.respectDnd}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, respectDnd: v }))}
                    label="Respetar No Molestar (DND)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.dndScheduleEnabled}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, dndScheduleEnabled: v }))}
                    label="Activar No Molestar por horario programado"
                    palette={palette}
                  />
                  {draftSettings.dndScheduleEnabled && (
                    <SettingRow
                      label="Horario DND (Inicio - Fin):"
                      labelWidth={labelWidth}
                      textColor={palette.textPrimary}
                    >
                      <input
                        type="text"
                        value={draftSettings.dndStartHour}
                        onChange={(e) =>
                          setDraftSettings((s) => ({ ...s, dndStartHour: e.target.value }))
                        }
                        className="w-24 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                        style={{
                          background: palette.bgInput,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      />
                      <span className="text-xs" style={{ color: palette.textMuted }}>a</span>
                      <input
                        type="text"
                        value={draftSettings.dndEndHour}
                        onChange={(e) =>
                          setDraftSettings((s) => ({ ...s, dndEndHour: e.target.value }))
                        }
                        className="w-24 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                        style={{
                          background: palette.bgInput,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      />
                    </SettingRow>
                  )}
                  <FluentCheckbox
                    checked={draftSettings.dndAutoFullscreen}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, dndAutoFullscreen: v }))}
                    label="Activar DND automáticamente en pantalla completa"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.dndAllowTrustedUrgent}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, dndAllowTrustedUrgent: v }))}
                    label="Permitir zumbidos/llamadas urgentes de pares verificados TOFU"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.allowMassPopups}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, allowMassPopups: v }))}
                    label="Permitir popups de mensajes masivos"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.muteAll}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, muteAll: v }))}
                    label="Silenciar todos los sonidos"
                    palette={palette}
                  />
                  <SettingRow
                    label="Cooldown zumbido (seg):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.nudgeCooldownSecs}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, nudgeCooldownSecs: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    SONIDOS POR EVENTO
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  {[
                    { key: 'sndPublicEnabled' as const, label: 'Sonido msg público' },
                    { key: 'sndPrivateEnabled' as const, label: 'Sonido msg privado' },
                    { key: 'sndFileEnabled' as const, label: 'Sonido archivo' },
                    { key: 'sndPresenceEnabled' as const, label: 'Sonido conexión/desc.' },
                    { key: 'sndNudgeEnabled' as const, label: 'Sonido zumbido' },
                    { key: 'sndMassEnabled' as const, label: 'Sonido aviso masivo' },
                    { key: 'sndCallEnabled' as const, label: 'Timbre llamada entrante' },
                    { key: 'sndUiEnabled' as const, label: 'Sonidos de interfaz' },
                  ].map((item) => (
                    <div key={item.key} className="flex items-center gap-2">
                      <div style={{ width: `${labelWidth}px` }} className="shrink-0">
                        <FluentCheckbox
                          checked={draftSettings[item.key]}
                          onChange={(v) =>
                            setDraftSettings((s) => ({ ...s, [item.key]: v }))
                          }
                          label={item.label}
                          palette={palette}
                        />
                      </div>
                      <input
                        type="text"
                        readOnly
                        placeholder="WAV embebido por defecto"
                        className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                        style={{
                          background: palette.bgInput,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      />
                      <button
                        type="button"
                        onClick={() => showNotice('Selector de archivo WAV nativo.')}
                        className="h-8.5 px-3 rounded-lg text-xs font-medium cursor-pointer"
                        style={{
                          background: palette.bgControl,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      >
                        WAV...
                      </button>
                    </div>
                  ))}
                  </div>
                </>
              )}

              {settingsTab === 3 && (
                <>
                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    HISTORIAL Y PRESENCIA
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <FluentCheckbox
                    checked={draftSettings.saveHistory}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, saveHistory: v }))}
                    label="Guardar historial local (SQLite)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.ephemeralMode}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, ephemeralMode: v }))}
                    label="Modo efímero / incógnito (sin persistencia)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.showDeletedPlaceholder}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, showDeletedPlaceholder: v }))}
                    label="Mostrar aviso 'Mensaje eliminado' en el chat al borrar (estilo WhatsApp)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.sendTyping}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, sendTyping: v }))}
                    label="Enviar indicador 'está escribiendo...'"
                    palette={palette}
                  />
                  <SettingRow
                    label="Auto-Away (minutos, 0=off):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.autoAwayMinutes}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, autoAwayMinutes: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    CONFIANZA CRIPTOGRÁFICA (TOFU) Y BLOQUEOS
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <div className="flex items-center gap-2.5">
                    <span className="text-[13px] flex-1" style={{ color: palette.textPrimary }}>
                      Contactos verificados (TOFU): {trustedSummary}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setPeers((prev) =>
                          prev.map((p) => ({ ...p, trust: 'Nuevo (sin fijar)' })),
                        );
                        showNotice('Contactos verificados limpiados.');
                      }}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Limpiar verificados
                    </button>
                  </div>
                  <div className="h-[1px]" style={{ background: palette.divider }} />
                  <div className="flex items-center gap-2.5">
                    <span className="text-[13px] flex-1" style={{ color: palette.textPrimary }}>
                      Pares bloqueados:{' '}
                      {blockedPeers.length ? blockedPeers.join(', ') : 'Ninguno'}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setBlockedPeers([]);
                        setPeers(INITIAL_PEERS);
                        showNotice('Lista de bloqueados limpiada.');
                      }}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Desbloquear todos
                    </button>
                  </div>
                  </div>
                </>
              )}

              {settingsTab === 4 && (
                <>
                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    TRANSFERENCIAS Y ALMACENAMIENTO
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <SettingRow
                    label="Carpeta de descargas:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.downloadDir}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, downloadDir: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                    <button
                      type="button"
                      onClick={() => showNotice('Selector de carpeta nativo.')}
                      className="h-8.5 px-3 rounded-lg text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Examinar...
                    </button>
                  </SettingRow>
                  <SettingRow
                    label="Política de aceptación:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <select
                      value={draftSettings.acceptPolicyIndex}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          acceptPolicyIndex: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Preguntar siempre</option>
                      <option value={1}>Auto-aceptar contactos verificados</option>
                      <option value={2}>Auto-aceptar menores al límite MB</option>
                    </select>
                  </SettingRow>
                  <FluentCheckbox
                    checked={draftSettings.enableSharedDropzone}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableSharedDropzone: v }))}
                    label="Habilitar Buzón compartido en LAN (Dropzone)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.enableSharedClipboard}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, enableSharedClipboard: v }))}
                    label="Permitir Portapapeles compartido (solo pares TOFU)"
                    palette={palette}
                  />
                  <SettingRow
                    label="Límite buzón compartido (MB):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <input
                      type="text"
                      value={draftSettings.dropzoneMaxMb}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, dropzoneMaxMb: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  </div>

                  <div className="text-[11px] font-bold tracking-[0.06em] px-1" style={{ color: palette.textMuted }}>
                    TEMA Y PERSONALIZACIÓN VISUAL FLUENT 2
                  </div>
                  <div
                    className="p-4 rounded-xl flex flex-col gap-3"
                    style={{
                      background: palette.bgSurface,
                      border: `1px solid ${palette.borderSubtle}`,
                    }}
                  >
                  <SettingRow label="Tema de interfaz:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <select
                      value={draftSettings.themeIndex}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          themeIndex: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Sistema (Windows)</option>
                      <option value={1}>Claro</option>
                      <option value={2}>Oscuro</option>
                    </select>
                  </SettingRow>
                  <SettingRow label="Color de acento:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {ACCENT_PRESETS.map((preset, idx) => {
                        const selected = draftSettings.accentIndex === idx;
                        return (
                          <button
                            key={preset.name}
                            type="button"
                            onClick={() =>
                              setDraftSettings((s) => ({ ...s, accentIndex: idx }))
                            }
                            className="h-7.5 px-2.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
                            style={{
                              background: selected ? palette.bgSelected : palette.bgControl,
                              color: palette.textPrimary,
                              border: `1px solid ${selected ? palette.accent : palette.borderSubtle}`,
                            }}
                          >
                            <span
                              className="w-3 h-3 rounded-full shrink-0"
                              style={{ background: isDark ? preset.dark : preset.light }}
                            />
                            <span>{preset.name}</span>
                          </button>
                        );
                      })}
                    </div>
                  </SettingRow>
                  <SettingRow label="Estilo de mensajes:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <select
                      value={draftSettings.layoutIndex}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          layoutIndex: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Compacto</option>
                      <option value={1}>Burbujas</option>
                      <option value={2}>Tarjetas modernas</option>
                      <option value={3}>IRC / Clásico</option>
                      <option value={4}>WhatsApp</option>
                      <option value={5}>Telegram</option>
                    </select>
                  </SettingRow>
                  <SettingRow label="Densidad vertical:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <select
                      value={draftSettings.messageDensity}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          messageDensity: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Normal</option>
                      <option value={1}>Compacta</option>
                      <option value={2}>Amplia</option>
                    </select>
                  </SettingRow>
                  <SettingRow label="Redondeo de burbujas:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <select
                      value={draftSettings.bubbleRadius}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          bubbleRadius: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <option value={0}>Recto (3 px)</option>
                      <option value={1}>Medio (8 px)</option>
                      <option value={2}>Redondeado (15 px)</option>
                    </select>
                  </SettingRow>
                  <SettingRow label="Tamaño de fuente (px):" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <input
                      type="text"
                      value={draftSettings.fontSize}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, fontSize: e.target.value }))
                      }
                      className="flex-1 h-8.5 px-2.5 rounded-lg text-xs outline-none tabular-nums"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <FluentCheckbox
                    checked={draftSettings.showAvatarsInChat}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, showAvatarsInChat: v }))}
                    label="Mostrar avatares junto a los mensajes"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.showTimestamps}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, showTimestamps: v }))}
                    label="Mostrar marcas de tiempo en chat"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.shortTimestamps}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, shortTimestamps: v }))}
                    label="Formato corto de hora (HH:MM sin segundos)"
                    palette={palette}
                  />
                  <FluentCheckbox
                    checked={draftSettings.glassEffect}
                    onChange={(v) => setDraftSettings((s) => ({ ...s, glassEffect: v }))}
                    label="Transparencia con desenfoque en ventanas flotantes y tooltips (Efecto cristal)"
                    palette={palette}
                  />
                  <SettingRow
                    label="Transparencia Acrylic (pop-ups y avisos):"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <div className="flex-1 flex items-center gap-2.5">
                      <input
                        type="range"
                        min={40}
                        max={100}
                        step={5}
                        value={draftSettings.acrylicOpacity}
                        onChange={(e) =>
                          setDraftSettings((s) => ({
                            ...s,
                            acrylicOpacity: Number(e.target.value),
                          }))
                        }
                        className="flex-1 cursor-pointer accent-current"
                        style={{ color: palette.accent }}
                      />
                      <span
                        className="w-10 text-right text-xs font-bold tabular-nums shrink-0"
                        style={{ color: palette.textPrimary }}
                      >
                        {draftSettings.acrylicOpacity}%
                      </span>
                    </div>
                  </SettingRow>
                  <SettingRow
                    label="Opacidad general de la ventana:"
                    labelWidth={labelWidth}
                    textColor={palette.textPrimary}
                  >
                    <div className="flex-1 flex items-center gap-2.5">
                      <input
                        type="range"
                        min={55}
                        max={100}
                        step={5}
                        value={draftSettings.windowOpacity}
                        onChange={(e) =>
                          setDraftSettings((s) => ({
                            ...s,
                            windowOpacity: Number(e.target.value),
                          }))
                        }
                        className="flex-1 cursor-pointer accent-current"
                        style={{ color: palette.accent }}
                      />
                      <span
                        className="w-10 text-right text-xs font-bold tabular-nums shrink-0"
                        style={{ color: palette.textPrimary }}
                      >
                        {draftSettings.windowOpacity}%
                      </span>
                    </div>
                  </SettingRow>
                  <div className="pt-2 flex flex-col gap-2">
                    <span className="text-xs font-semibold" style={{ color: palette.textPrimary }}>
                      Fondo del área de chat (sólidos, degradados y personalizado):
                    </span>
                    <div className="flex flex-wrap gap-1.5">
                      {CHAT_BG_PRESETS.map((bg) => {
                        const selected = draftSettings.chatBgPreset === bg.id;
                        return (
                          <button
                            key={`bg-${bg.id}`}
                            type="button"
                            onClick={() =>
                              setDraftSettings((s) => ({ ...s, chatBgPreset: bg.id }))
                            }
                            className="h-8 px-2.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
                            style={{
                              background: selected ? palette.bgSelected : palette.bgControl,
                              color: palette.textPrimary,
                              border: `1px solid ${selected ? palette.accent : palette.borderSubtle}`,
                            }}
                          >
                            <span
                              className="w-4 h-4 rounded shrink-0 border"
                              style={{
                                background: isDark ? bg.dark : bg.light,
                                borderColor: palette.borderStrong,
                              }}
                            />
                            <span>{bg.label}</span>
                          </button>
                        );
                      })}
                      <div
                        className="h-8 px-2 rounded-lg flex items-center gap-1.5"
                        style={{
                          background:
                            draftSettings.chatBgPreset === 10 ? palette.bgSelected : palette.bgControl,
                          border: `1px solid ${
                            draftSettings.chatBgPreset === 10 ? palette.accent : palette.borderSubtle
                          }`,
                        }}
                      >
                        <input
                          type="color"
                          value={
                            /^#[0-9A-Fa-f]{6}$/.test(draftSettings.chatBgCustom)
                              ? draftSettings.chatBgCustom
                              : '#1E293B'
                          }
                          onChange={(e) =>
                            setDraftSettings((s) => ({
                              ...s,
                              chatBgPreset: 10,
                              chatBgCustom: e.target.value.toUpperCase(),
                            }))
                          }
                          className="w-5 h-5 rounded border-0 bg-transparent cursor-pointer p-0"
                        />
                        <input
                          type="text"
                          value={draftSettings.chatBgCustom}
                          onChange={(e) =>
                            setDraftSettings((s) => ({
                              ...s,
                              chatBgPreset: 10,
                              chatBgCustom: e.target.value,
                            }))
                          }
                          placeholder="#1E293B"
                          className="w-20 text-xs font-mono bg-transparent outline-none"
                          style={{ color: palette.textPrimary }}
                        />
                      </div>
                    </div>
                  </div>
                  </div>
                </>
              )}
            </div>
          </div>
        </div>
      )}

      {showGlobalSearch && (
        <div
          className="fixed inset-0 z-50 flex items-start justify-center pt-16 p-4"
          style={{ background: 'rgba(0,0,0,0.48)' }}
          onClick={() => setShowGlobalSearch(false)}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-xl rounded-xl p-4 flex flex-col gap-3 shadow-2xl"
            style={{
              background: activeSettings.glassEffect ? palette.glassBase : palette.bgSurface,
              backdropFilter: activeSettings.glassEffect ? 'blur(20px)' : 'none',
              WebkitBackdropFilter: activeSettings.glassEffect ? 'blur(20px)' : 'none',
              border: `1px solid ${activeSettings.glassEffect ? palette.glassBorder : palette.borderStrong}`,
              maxHeight: '75vh',
            }}
          >
            <div className="flex items-center gap-2">
              <Search className="w-4 h-4 shrink-0" style={{ color: palette.accent }} />
              <input
                type="text"
                autoFocus
                value={globalSearchQuery}
                onChange={(e) => setGlobalSearchQuery(e.target.value)}
                placeholder="Buscar mensajes, canales, archivos o encuestas en todo LanEco..."
                className="flex-1 h-9 px-3 rounded-lg text-xs outline-none"
                style={{
                  background: palette.bgInput,
                  color: palette.textPrimary,
                  border: `1px solid ${palette.borderSubtle}`,
                }}
              />
              <button
                type="button"
                onClick={() => setShowGlobalSearch(false)}
                className="w-8 h-8 rounded-lg flex items-center justify-center cursor-pointer"
                style={{ color: palette.textPrimary }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="text-[11px] font-semibold" style={{ color: palette.textMuted }}>
              {globalSearchResults.length} resultado(s)
            </div>
            <div className="flex-1 min-h-[140px] overflow-y-auto flex flex-col gap-1.5">
              {globalSearchResults.length === 0 ? (
                <div className="py-8 text-center text-xs" style={{ color: palette.textSecondary }}>
                  No se encontraron mensajes con "{globalSearchQuery}".
                </div>
              ) : (
                globalSearchResults.map((res, rIdx) => {
                  const scope = res.privatePeerId
                    ? `Privado · ${peers.find((p) => p.peerId === res.privatePeerId)?.nickname || res.sender}`
                    : res.channel;
                  return (
                    <button
                      key={`gs-${res.msgId}-${rIdx}`}
                      type="button"
                      onClick={() => {
                        if (res.privatePeerId) {
                          const p = peers.find((x) => x.peerId === res.privatePeerId);
                          openPrivateChat(res.privatePeerId, p?.nickname || res.sender);
                        } else {
                          selectChatTab(res.channel, res.channel === '#Main' ? 'main' : 'channel');
                        }
                        setShowGlobalSearch(false);
                        if (res.msgId > 0) {
                          jumpToMessageId(res.msgId);
                        }
                      }}
                      className="p-2.5 rounded-lg text-left flex flex-col gap-1 cursor-pointer transition hover:opacity-90"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      <div className="flex items-center justify-between gap-2 text-[11px]">
                        <span className="font-bold" style={{ color: palette.accent }}>
                          {res.sender} · {scope}
                        </span>
                        <span className="tabular-nums" style={{ color: palette.textMuted }}>
                          {res.timestamp}
                        </span>
                      </div>
                      <div className="text-xs truncate" style={{ color: palette.textPrimary }}>
                        {res.text || res.poll?.question || res.fileTitle || res.folderTitle || 'Mensaje multimedia'}
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>
        </div>
      )}

      {showDebugLogModal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: 'rgba(0,0,0,0.55)' }}
          onClick={() => setShowDebugLogModal(false)}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl rounded-xl p-4 flex flex-col gap-3 shadow-2xl"
            style={{
              background: palette.bgSurface,
              border: `1px solid ${palette.borderStrong}`,
              maxHeight: '80vh',
            }}
          >
            <div className="flex items-center justify-between gap-2">
              <div className="text-sm font-bold" style={{ color: palette.textPrimary }}>
                Log de depuración (laneco-debug.log)
              </div>
              <button
                type="button"
                onClick={() => setShowDebugLogModal(false)}
                className="w-7 h-7 rounded flex items-center justify-center cursor-pointer"
                style={{ color: palette.textPrimary }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <pre
              className="flex-1 min-h-[200px] overflow-auto p-3 rounded-lg text-[11px] font-mono whitespace-pre-wrap break-all"
              style={{
                background: palette.bgBase,
                color: palette.textSecondary,
                border: `1px solid ${palette.borderSubtle}`,
              }}
            >
              {debugLogs.join('\n')}
            </pre>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  navigator.clipboard?.writeText(debugLogs.join('\n')).catch(() => {});
                  showNotice('Contenido del log copiado.');
                }}
                className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
                style={{
                  background: palette.bgControl,
                  color: palette.textPrimary,
                  border: `1px solid ${palette.borderSubtle}`,
                }}
              >
                Copiar todo
              </button>
              <button
                type="button"
                onClick={() => setShowDebugLogModal(false)}
                className="h-8 px-3 rounded text-xs font-semibold cursor-pointer"
                style={{ background: palette.accent, color: palette.accentFg }}
              >
                Cerrar
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function SettingRow({
  label,
  labelWidth,
  textColor,
  children,
}: {
  label: string;
  labelWidth: number;
  textColor: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center gap-2.5">
      <div
        className="text-[13px] shrink-0 break-words"
        style={{ width: `${labelWidth}px`, color: textColor }}
      >
        {label}
      </div>
      <div className="flex-1 flex items-center gap-2 min-w-0">{children}</div>
    </div>
  );
}

function FluentCheckbox({
  checked,
  onChange,
  label,
  palette,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  palette: {
    bgControl: string;
    borderStrong: string;
    accent: string;
    accentFg: string;
    textPrimary: string;
  };
}) {
  return (
    <button
      type="button"
      onClick={() => onChange(!checked)}
      className="flex items-center gap-2.5 text-left cursor-pointer py-0.5"
    >
      <span
        className="w-4.5 h-4.5 rounded flex items-center justify-center shrink-0 transition"
        style={{
          background: checked ? palette.accent : palette.bgControl,
          border: `1px solid ${checked ? palette.accent : palette.borderStrong}`,
          color: palette.accentFg,
        }}
      >
        {checked && <Check className="w-3 h-3 stroke-[3]" />}
      </span>
      <span className="text-[13px]" style={{ color: palette.textPrimary }}>
        {label}
      </span>
    </button>
  );
}
