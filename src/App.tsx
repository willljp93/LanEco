import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  Ban,
  Bell,
  Camera,
  Check,
  Copy,
  FileText,
  Folder,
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
  MoreVertical,
  PanelLeft,
  PanelRight,
  Paperclip,
  Pencil,
  Plus,
  RefreshCw,
  Reply,
  Send,
  Settings,
  ShieldCheck,
  Smile,
  Sun,
  Moon,
  Trash2,
  User,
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
}

interface ChatMessageItem {
  msgId: number;
  channel: string;
  privatePeerId?: string;
  sender: string;
  timestamp: string;
  text: string;
  linkUrl?: string;
  imageUrl?: string;
  isSystem: boolean;
  isOwn: boolean;
  isEdited?: boolean;
}

interface TransferItem {
  transferId: number;
  title: string;
  progressPercent: number;
  statusText: string;
  pendingDecision: boolean;
  isPaused: boolean;
  isActive: boolean;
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
  saveHistory: boolean;
  ephemeralMode: boolean;
  sendTyping: boolean;
  autoAwayMinutes: string;
  downloadDir: string;
  acceptPolicyIndex: number;
  autoAcceptMaxMb: string;
  bwLimitKbps: string;
  conflictPolicyIndex: number;
  themeIndex: number; // 0 = Sistema, 1 = Claro, 2 = Oscuro
  fontSize: string;
  showTimestamps: boolean;
  shortTimestamps: boolean;
  layoutIndex: number; // 0 = Compacto, 1 = Burbujas, 2 = Tarjetas, 3 = IRC
  accentIndex: number; // 0 = Azul, 1 = Esmeralda, 2 = Violeta, 3 = Ámbar, 4 = Coral
  showAvatarsInChat: boolean;
  messageDensity: number; // 0 = Normal, 1 = Compacta, 2 = Amplia
  bubbleRadius: number; // 0 = Recto, 1 = Medio, 2 = Redondeado
}

const INITIAL_PEERS: PeerItem[] = [
  {
    peerId: '9f4a21c8e301',
    nickname: 'William',
    addr: '192.168.1.42:45555',
    trust: 'Verificado (TOFU)',
    status: 'Disponible',
    statusMessage: 'En línea · LAN Gigabit',
  },
  {
    peerId: '3c8b77d019ab',
    nickname: 'Sofía_Diseño',
    addr: '192.168.1.58:45555',
    trust: 'Verificado (TOFU)',
    status: 'Ausente',
    statusMessage: 'Revisando mockups',
  },
  {
    peerId: 'a12e55f980cd',
    nickname: 'Carlos_Dev',
    addr: '10.147.20.14:45555',
    trust: 'Nuevo (sin fijar)',
    status: 'Ocupado',
    statusMessage: 'Compilando release',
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
    sender: 'William',
    timestamp: '17:51:04',
    text: 'Hola! Ya quedó listo el canal general P2P sin servidores centrales.',
    isSystem: false,
    isOwn: false,
  },
  {
    msgId: 2,
    channel: '#Main',
    sender: 'Nodo2',
    timestamp: '17:52:55',
    text: 'Perfecto, recibiendo mensajes y transferencias por QUIC sin cortes.',
    linkUrl: 'https://laneco.local/docs',
    isSystem: false,
    isOwn: true,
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
  },
];

const INITIAL_TRANSFERS: TransferItem[] = [
  {
    transferId: 1,
    title: 'laneco-win64-setup.msi',
    progressPercent: 68,
    statusText: 'Recibiendo de William · 14.2 MB/s',
    pendingDecision: false,
    isPaused: false,
    isActive: true,
  },
  {
    transferId: 2,
    title: 'Activos_Diseno_UI.zip',
    progressPercent: 0,
    statusText: 'Oferta entrante de Sofía_Diseño · 24.5 MB',
    pendingDecision: true,
    isPaused: false,
    isActive: false,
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
  'General',
  'Red P2P',
  'Notificaciones y Sonidos',
  'Privacidad y Seguridad',
  'Transferencias y Apariencia',
];

const ACCENT_PRESETS = [
  { name: 'Azul Fluent', dark: '#60CDFF', light: '#0067C0', darkFg: '#0B1924', lightFg: '#FFFFFF' },
  { name: 'Esmeralda', dark: '#34D399', light: '#059669', darkFg: '#052E1E', lightFg: '#FFFFFF' },
  { name: 'Violeta', dark: '#C084FC', light: '#7C3AED', darkFg: '#1E1035', lightFg: '#FFFFFF' },
  { name: 'Ámbar', dark: '#FBBF24', light: '#D97706', darkFg: '#271A03', lightFg: '#FFFFFF' },
  { name: 'Coral', dark: '#FB7185', light: '#E11D48', darkFg: '#2C0711', lightFg: '#FFFFFF' },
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
    typeof window !== 'undefined' &&
    window.matchMedia?.('(prefers-color-scheme: dark)').matches
      ? true
      : true,
  );

  useEffect(() => {
    const mq = window.matchMedia?.('(prefers-color-scheme: dark)');
    if (!mq) return;
    const handler = (e: MediaQueryListEvent) => setOsDark(e.matches);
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
      saveHistory: true,
      ephemeralMode: false,
      sendTyping: true,
      autoAwayMinutes: '10',
      downloadDir: 'C:\\Users\\Usuario\\Downloads\\LanEco',
      acceptPolicyIndex: 0,
      autoAcceptMaxMb: '25',
      bwLimitKbps: '',
      conflictPolicyIndex: 0,
      themeIndex: 2, // Oscuro por defecto para coincidir con Windows Dark
      fontSize: '14',
      showTimestamps: true,
      shortTimestamps: false,
      layoutIndex: 1,
      accentIndex: 0,
      showAvatarsInChat: true,
      messageDensity: 0,
      bubbleRadius: 1,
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
  const [showDetailsPanel, setShowDetailsPanel] = useState(true);
  const [detailsTab, setDetailsTab] = useState<0 | 1>(0);

  const [showFirewallBanner, setShowFirewallBanner] = useState(false);
  const [massBanner, setMassBanner] = useState('');
  const [showMassCompose, setShowMassCompose] = useState(false);
  const [massDraft, setMassDraft] = useState('');
  const [showChannelJoin, setShowChannelJoin] = useState(false);
  const [joinChannelName, setJoinChannelName] = useState('#soporte');
  const [joinChannelPass, setJoinChannelPass] = useState('');

  const [replyTo, setReplyTo] = useState<{ id: number; preview: string } | null>(null);
  const [editingMsg, setEditingMsg] = useState<{ id: number; original: string } | null>(null);
  const [forwardMsg, setForwardMsg] = useState<ChatMessageItem | null>(null);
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
  const [hoverTooltip, setHoverTooltip] = useState('');
  const [isShaking, setIsShaking] = useState(false);
  const [debugLogs, setDebugLogs] = useState<string[]>(() => [
    `[${new Date().toISOString()}] INFO LanEco UI preview iniciado (modo desarrollo)`,
  ]);
  const [showDebugLogModal, setShowDebugLogModal] = useState(false);

  const chatBottomRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const statusInputRef = useRef<HTMLInputElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const chatImageInputRef = useRef<HTMLInputElement>(null);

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
  const sidebarWidth = windowSize.width < 940 ? 226 : 254;
  const panelWidth = windowSize.width < 960 ? 248 : 296;
  const labelWidth = windowSize.width < 860 ? 155 : 210;

  const accentPreset = ACCENT_PRESETS[activeSettings.accentIndex] ?? ACCENT_PRESETS[0];

  const palette = useMemo(
    () =>
      isDark
        ? {
            bgBase: '#202020',
            bgSidebar: '#1A1A1A',
            bgSurface: '#2C2C2C',
            bgSurfaceAlt: '#262626',
            bgInput: '#2B2B2B',
            bgControl: '#323232',
            bgHover: 'rgba(255,255,255,0.07)',
            bgSelected: `${accentPreset.dark}29`,
            borderSubtle: 'rgba(255,255,255,0.09)',
            borderStrong: 'rgba(255,255,255,0.18)',
            textPrimary: '#F4F4F5',
            textSecondary: '#D4D4D8',
            textMuted: '#9CA3AF',
            accent: accentPreset.dark,
            accentFg: accentPreset.darkFg,
            ownBubbleBg: `${accentPreset.dark}26`,
            ownBubbleBorder: `${accentPreset.dark}73`,
            warningBg: 'rgba(245, 158, 11, 0.15)',
            infoBg: `${accentPreset.dark}24`,
            dangerBg: 'rgba(239, 68, 68, 0.16)',
            dangerFg: '#F87171',
            channelAccent: '#10B981',
            channelTint: 'rgba(16, 185, 129, 0.15)',
            privateAccent: '#A855F7',
            privateTint: 'rgba(168, 85, 247, 0.16)',
          }
        : {
            bgBase: '#F6F6F7',
            bgSidebar: '#EFEFF1',
            bgSurface: '#FFFFFF',
            bgSurfaceAlt: '#F3F3F5',
            bgInput: '#FFFFFF',
            bgControl: '#FFFFFF',
            bgHover: 'rgba(0,0,0,0.05)',
            bgSelected: `${accentPreset.light}1F`,
            borderSubtle: 'rgba(0,0,0,0.09)',
            borderStrong: 'rgba(0,0,0,0.18)',
            textPrimary: '#18181B',
            textSecondary: '#3F3F46',
            textMuted: '#71717A',
            accent: accentPreset.light,
            accentFg: accentPreset.lightFg,
            ownBubbleBg: `${accentPreset.light}18`,
            ownBubbleBorder: `${accentPreset.light}61`,
            warningBg: 'rgba(245, 158, 11, 0.14)',
            infoBg: `${accentPreset.light}1A`,
            dangerBg: 'rgba(239, 68, 68, 0.12)',
            dangerFg: '#DC2626',
            channelAccent: '#059669',
            channelTint: 'rgba(16, 185, 129, 0.13)',
            privateAccent: '#9333EA',
            privateTint: 'rgba(168, 85, 247, 0.13)',
          },
    [isDark, accentPreset],
  );

  const visibleMessages = useMemo(() => {
    if (privateTargetId) {
      return messages.filter((m) => m.privatePeerId === privateTargetId);
    }
    return messages.filter((m) => !m.privatePeerId && m.channel === activeChannel);
  }, [messages, activeChannel, privateTargetId]);

  const selectedPeer = useMemo(
    () => peers.find((p) => p.peerId === selectedPeerId) ?? null,
    [peers, selectedPeerId],
  );

  useEffect(() => {
    chatBottomRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [visibleMessages.length, activeChannel, privateTargetId]);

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
    title: tooltip,
    onMouseEnter: () => setHoverTooltip(tooltip),
    onMouseLeave: () => setHoverTooltip((curr) => (curr === tooltip ? '' : curr)),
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

  const pushMessage = (
    text: string,
    opts?: {
      isSystem?: boolean;
      isOwn?: boolean;
      sender?: string;
      channel?: string;
      privatePeerId?: string;
      imageUrl?: string;
      linkUrl?: string;
    },
  ) => {
    setMessages((prev) => [
      ...prev,
      {
        msgId: opts?.isSystem ? 0 : Date.now() + Math.floor(Math.random() * 1000),
        channel: opts?.channel ?? activeChannel,
        privatePeerId: opts?.privatePeerId ?? (privateTargetId || undefined),
        sender: opts?.sender ?? (opts?.isSystem ? 'Sistema' : settings.nickname),
        timestamp: activeSettings.showTimestamps ? nowTime() : '',
        text,
        linkUrl: opts?.linkUrl,
        imageUrl: opts?.imageUrl,
        isSystem: Boolean(opts?.isSystem),
        isOwn: opts?.isOwn ?? !opts?.isSystem,
      },
    ]);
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
          'Comandos disponibles:\n/me <acción> · /msg <par> <texto> · /join <#canal> [clave] · /leave [#canal]\n/nick <nombre> · /topic <tema> · /mass <aviso> · /nudge · /whois <par> · /clear',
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
    }

    const body = replyTo ? `[Respuesta a: ${replyTo.preview.slice(0, 36)}] ${trimmed}` : trimmed;
    pushMessage(body, { isOwn: true });
    setReplyTo(null);

    if (!privateTargetId && peers.length > 0 && settings.sendTyping) {
      setTypingHint(`${peers[0].nickname} está escribiendo...`);
      window.setTimeout(() => setTypingHint(''), 1400);
    }
  };

  const handleCopyMessage = (msg: ChatMessageItem) => {
    const payload = msg.text || msg.linkUrl || '';
    if (!payload) return;
    navigator.clipboard?.writeText(payload).catch(() => {});
    showNotice('Mensaje copiado al portapapeles.');
  };

  const handleDeleteMessage = (msg: ChatMessageItem) => {
    setMessages((prev) => prev.filter((m) => m !== msg));
    if (editingMsg && editingMsg.id === msg.msgId) {
      setEditingMsg(null);
      setDraftText('');
    }
    showNotice('Mensaje eliminado.');
  };

  const handleForwardTo = (
    targetKind: 'main' | 'channel' | 'private',
    targetId: string,
    targetLabel: string,
  ) => {
    if (!forwardMsg) return;
    const baseText = forwardMsg.text || forwardMsg.linkUrl || '';
    const fwdText = baseText ? `[Reenviado de ${forwardMsg.sender}] ${baseText}` : '';
    if (targetKind === 'private') {
      ensureChatTab(targetId, targetLabel, 'private');
      pushMessage(fwdText, {
        isOwn: true,
        privatePeerId: targetId,
        channel: '#Main',
        imageUrl: forwardMsg.imageUrl,
        linkUrl: forwardMsg.linkUrl,
      });
    } else {
      pushMessage(fwdText, {
        isOwn: true,
        channel: targetId,
        privatePeerId: undefined,
        imageUrl: forwardMsg.imageUrl,
        linkUrl: forwardMsg.linkUrl,
      });
    }
    setForwardMsg(null);
    showNotice(`Mensaje reenviado a ${targetLabel}.`);
  };

  const triggerNudge = () => {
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

  const simulateSendFile = (label: string) => {
    const peer = privateTargetId
      ? peers.find((p) => p.peerId === privateTargetId)
      : null;
    const scopeLabel = peer ? peer.nickname : `${activeChannel} (todos los conectados)`;
    const id = Date.now() + Math.floor(Math.random() * 1000);
    setTransfers((prev) => [
      {
        transferId: id,
        title: label,
        progressPercent: 18,
        statusText: `Enviando a ${scopeLabel} · QUIC`,
        pendingDecision: false,
        isPaused: false,
        isActive: true,
      },
      ...prev,
    ]);
    setDetailsTab(1);
    setShowDetailsPanel(true);
    pushMessage(`Enviando "${label}" a ${scopeLabel}...`, { isSystem: true });
  };

  const handleSendChatImages = (files: FileList | null) => {
    if (!files || files.length === 0) return;
    const targetPeer = privateTargetId
      ? peers.find((p) => p.peerId === privateTargetId)
      : null;
    const scopeLabel = targetPeer ? targetPeer.nickname : `${activeChannel} (todos los conectados)`;
    Array.from(files).forEach((file, idx) => {
      const reader = new FileReader();
      reader.onload = () => {
        const dataUrl = typeof reader.result === 'string' ? reader.result : '';
        if (!dataUrl) return;
        pushMessage('', { isOwn: true, imageUrl: dataUrl });
        setTransfers((prev) => [
          {
            transferId: Date.now() + idx + Math.floor(Math.random() * 1000),
            title: file.name,
            progressPercent: 100,
            statusText: `Imagen enviada a ${scopeLabel} (BLAKE3 OK)`,
            pendingDecision: false,
            isPaused: false,
            isActive: false,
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

      {/* Toast flotante no intrusivo + Tooltip HUD + Preview notificación Windows */}
      {hoverTooltip && (
        <div
          className="fixed bottom-4 left-1/2 -translate-x-1/2 z-50 px-3 py-1.5 rounded-full text-[11px] font-semibold shadow-lg pointer-events-none flex items-center gap-1.5"
          style={{
            background: palette.bgSurface,
            color: palette.textPrimary,
            border: `1px solid ${palette.borderStrong}`,
          }}
        >
          <Info className="w-3.5 h-3.5 shrink-0" style={{ color: palette.accent }} />
          <span>{hoverTooltip}</span>
        </div>
      )}

      {toastMsg && (
        <div
          className="fixed bottom-4 right-4 z-50 px-3.5 py-2 rounded-lg text-xs font-medium shadow-lg"
          style={{
            background: palette.bgSurface,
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
            background: palette.bgSurface,
            color: palette.textPrimary,
            border: `1px solid ${palette.borderStrong}`,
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
          className={`flex-1 min-h-0 overflow-hidden ${isShaking ? 'animate-pulse' : ''}`}
          style={{
            display: 'grid',
            gridTemplateColumns: `${effectiveShowSidebar ? sidebarWidth : 0}px minmax(0, 1fr) ${showDetailsPanel ? panelWidth : 0}px`,
            transition: 'grid-template-columns 0.15s ease-in-out',
          }}
        >
          {/* 1) SIDEBAR IZQUIERDO (colapsable y auto-ocultable en ventanas estrechas) */}
          {effectiveShowSidebar && (
            <aside
              className="h-full shrink-0 flex flex-col overflow-hidden min-w-0"
              style={{
                width: `${sidebarWidth}px`,
                background: palette.bgSidebar,
                borderRight: `1px solid ${palette.borderSubtle}`,
              }}
            >
            <div className="p-2.5 flex flex-col gap-2.5 h-full min-h-0 min-w-0 overflow-hidden">
              {/* Marca + Settings */}
              <div className="flex items-center gap-2 min-w-0">
                <img src="/icon.png" alt="LanEco" className="w-5.5 h-5.5 rounded shrink-0" />
                <span
                  className="text-base font-bold flex-1 truncate min-w-0"
                  style={{ color: palette.textPrimary }}
                >
                  LanEco
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setDraftSettings(settings);
                    setShowSettings(true);
                  }}
                  className="w-7.5 h-7.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{ color: palette.textPrimary, border: '1px solid transparent' }}
                  onMouseEnter={(e) => {
                    e.currentTarget.style.background = palette.bgHover;
                    e.currentTarget.style.borderColor = palette.borderStrong;
                    setHoverTooltip('Abrir configuración');
                  }}
                  onMouseLeave={(e) => {
                    e.currentTarget.style.background = 'transparent';
                    e.currentTarget.style.borderColor = 'transparent';
                    setHoverTooltip('');
                  }}
                  title="Abrir configuración"
                >
                  <Settings className="w-4 h-4" />
                </button>
              </div>

              {/* Tarjeta de Perfil Propio */}
              <div
                className="p-2 rounded-lg flex flex-col gap-2 min-w-0 overflow-hidden"
                style={{
                  background: palette.bgSurface,
                  border: `1px solid ${palette.borderSubtle}`,
                }}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <div className="relative shrink-0">
                    <button
                      type="button"
                      onClick={() => fileInputRef.current?.click()}
                      {...tipProps('Clic para cambiar foto de perfil')}
                      className="group relative w-9 h-9 rounded-full flex items-center justify-center cursor-pointer overflow-hidden shadow-sm transition-transform hover:scale-105"
                      style={{ background: palette.accent, color: palette.accentFg }}
                    >
                      {settings.avatarUrl ? (
                        <img src={settings.avatarUrl} alt="Avatar" className="w-full h-full object-cover" />
                      ) : (
                        <User className="w-4.5 h-4.5" />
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
                      className="w-full min-w-0 h-6.5 px-1.5 rounded text-xs outline-none cursor-pointer"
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

                <div className="flex items-center gap-1 min-w-0">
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
                    className="flex-1 min-w-0 h-7 px-2 rounded text-xs outline-none"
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
                    className="w-7 h-7 rounded flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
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
                <div className="flex items-center justify-between px-1">
                  <span
                    className="text-[11px] font-bold tracking-wider truncate"
                    style={{ color: palette.textMuted }}
                  >
                    USUARIOS EN RED ({peers.length})
                  </span>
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
                      className="p-3 rounded-md text-center"
                      style={{
                        background: palette.bgSurface,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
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
                            setShowDetailsPanel(true);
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
                          className="group min-h-[52px] px-2 py-1.5 rounded-md flex items-center gap-2 cursor-pointer transition shrink-0 min-w-0"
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
                          <div className="relative w-8.5 h-8.5 shrink-0">
                            <div
                              className="w-8.5 h-8.5 rounded-full flex items-center justify-center"
                              style={{
                                background: isDm ? palette.accent : palette.bgSurface,
                                border: `1px solid ${palette.borderStrong}`,
                                color: isDm ? palette.accentFg : palette.textSecondary,
                              }}
                            >
                              <User className="w-4 h-4" />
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
                            className="w-6.5 h-6.5 rounded flex items-center justify-center opacity-70 group-hover:opacity-100 cursor-pointer transition-all duration-150 hover:scale-110 shrink-0"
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
            className="min-w-0 h-full flex flex-col overflow-hidden"
            style={{ background: palette.bgBase }}
          >
            {/* Cabecera del Chat */}
            <header
              className="h-13 px-3 flex items-center gap-2 shrink-0"
              style={{ borderBottom: `1px solid ${palette.borderSubtle}` }}
            >
              <button
                type="button"
                onClick={() => {
                  if (windowSize.width < 840) {
                    setSidebarForcedOpen((v) => !v);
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
                      <div className="flex items-center gap-1.5">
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
                          ? 'Conversación privada cifrada 1 a 1 · Arrastra archivos para enviar'
                          : 'Canal general P2P'}
                      </div>
                    </div>
                  </>
                );
              })()}

              <div className="flex items-center gap-1 shrink-0">
                {!privateTargetId && activeChannel !== '#Main' && (
                  <button
                    type="button"
                    onClick={() => leaveChannel(activeChannel)}
                    {...tipProps(`Salir del grupo ${activeChannel}`)}
                    className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                    style={{ color: palette.dangerFg }}
                  >
                    <LogOut className="w-4 h-4" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={clearCurrentChat}
                  {...tipProps('Limpiar mensajes de este chat')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{ color: palette.textPrimary }}
                >
                  <Trash2 className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={triggerNudge}
                  {...tipProps('Enviar zumbido de atención')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{ color: palette.textPrimary }}
                >
                  <Bell className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={() => setShowMassCompose((v) => !v)}
                  {...tipProps('Enviar aviso masivo prioritario')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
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
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: showChannelJoin ? palette.bgSelected : 'transparent',
                    color: showChannelJoin ? palette.accent : palette.textPrimary,
                  }}
                >
                  <Plus className="w-4 h-4" />
                </button>
                <button
                  type="button"
                  onClick={() => setShowDetailsPanel((v) => !v)}
                  {...tipProps('Mostrar u ocultar detalles y transferencias')}
                  className="relative w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer transition-all duration-150 hover:scale-105"
                  style={{
                    background: showDetailsPanel ? palette.bgSelected : 'transparent',
                    color: showDetailsPanel ? palette.accent : palette.textPrimary,
                    border: showDetailsPanel ? `1px solid ${palette.borderStrong}` : 'none',
                  }}
                >
                  <PanelRight className="w-4 h-4" />
                  {transfers.length > 0 && (
                    <span
                      className="absolute top-0.5 right-0.5 min-w-[15px] h-[15px] px-1 rounded-full text-[9px] font-bold flex items-center justify-center"
                      style={{ background: palette.accent, color: palette.accentFg }}
                    >
                      {transfers.length}
                    </span>
                  )}
                </button>
              </div>
            </header>

            {/* Material 3 Primary Tabs (Main / Canales / Privados) */}
            <nav
              className="h-11 px-2.5 flex items-stretch gap-1 overflow-x-auto shrink-0"
              style={{
                background: palette.bgSidebar,
                borderBottom: `1px solid ${palette.borderSubtle}`,
              }}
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

            {/* Banners Contextuales */}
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

            {/* Historial de Mensajes (sin superposición) */}
            <div className="flex-1 min-h-0 overflow-y-auto px-3 py-3 flex flex-col gap-1.5">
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

                  if (msg.isSystem) {
                    return (
                      <div key={`${msg.timestamp}-${idx}`} className="flex justify-center py-1 px-4">
                        <div
                          className="max-w-[82%] px-3.5 py-2 rounded-md text-xs text-center whitespace-pre-wrap break-words leading-relaxed"
                          style={{
                            background: palette.bgSurfaceAlt,
                            color: palette.textSecondary,
                            border: `1px solid ${palette.borderSubtle}`,
                          }}
                        >
                          {msg.timestamp ? `${msg.timestamp} · ${msg.text}` : msg.text}
                        </div>
                      </div>
                    );
                  }

                  const canEdit = msg.isOwn && !msg.imageUrl && Boolean(msg.text);

                  const actionToolbar = (
                    <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
                      {msg.msgId > 0 && (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setReplyTo({
                              id: msg.msgId,
                              preview: `${msg.sender}: ${msg.text || msg.linkUrl || 'Imagen'}`,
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
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setForwardMsg(msg);
                        }}
                        {...tipProps('Reenviar a otro canal o usuario')}
                        className="w-6 h-5.5 rounded flex items-center justify-center cursor-pointer transition-all hover:scale-110"
                        style={{ color: palette.textSecondary }}
                      >
                        <Forward className="w-3.5 h-3.5" />
                      </button>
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

                  if (layoutStyle === 3) {
                    return (
                      <div
                        key={`${msg.msgId}-${idx}`}
                        className={`group flex items-baseline gap-2 px-3 ${padPy} rounded hover:bg-white/5 transition`}
                      >
                        {msg.timestamp && (
                          <span className="text-[11px] font-mono shrink-0" style={{ color: palette.textMuted }}>
                            [{msg.timestamp}]
                          </span>
                        )}
                        <span
                          className="text-xs font-bold shrink-0"
                          style={{ color: msg.isOwn ? palette.accent : palette.channelAccent }}
                        >
                          &lt;{msg.sender}&gt;
                        </span>
                        <span
                          className="flex-1 whitespace-pre-wrap break-words leading-snug"
                          style={{ fontSize: `${fontPx}px`, color: palette.textPrimary }}
                        >
                          {msg.text}
                          {msg.isEdited && (
                            <span className="ml-1.5 text-[10px] italic" style={{ color: palette.textMuted }}>
                              (editado)
                            </span>
                          )}
                        </span>
                        {actionToolbar}
                      </div>
                    );
                  }

                  if (layoutStyle === 2) {
                    return (
                      <div key={`${msg.msgId}-${idx}`} className={`px-2 ${padPy}`}>
                        <div
                          className="group w-full px-3.5 py-2.5 transition"
                          style={{
                            borderRadius: radiusCss,
                            background: msg.isOwn ? palette.ownBubbleBg : palette.bgSurface,
                            border: `1px solid ${msg.isOwn ? palette.ownBubbleBorder : palette.borderSubtle}`,
                          }}
                        >
                          <div className="flex items-center gap-2 mb-1">
                            {activeSettings.showAvatarsInChat && (
                              <div
                                className="w-6 h-6 rounded-full flex items-center justify-center shrink-0"
                                style={{
                                  background: palette.bgBase,
                                  border: `1px solid ${palette.borderSubtle}`,
                                  color: palette.accent,
                                }}
                              >
                                <User className="w-3.5 h-3.5" />
                              </div>
                            )}
                            <span
                              className="text-xs font-bold"
                              style={{ color: msg.isOwn ? palette.accent : palette.textPrimary }}
                            >
                              {msg.sender}
                            </span>
                            {msg.timestamp && (
                              <span className="text-[11px]" style={{ color: palette.textMuted }}>
                                {msg.timestamp}
                              </span>
                            )}
                            {msg.isEdited && (
                              <span className="text-[10px] italic" style={{ color: palette.textMuted }}>
                                (editado)
                              </span>
                            )}
                            <span className="flex-1" />
                            {actionToolbar}
                          </div>
                          {msg.imageUrl && (
                            <div
                              className="mt-1 rounded-md overflow-hidden border max-w-[300px]"
                              style={{ background: palette.bgBase, borderColor: palette.borderSubtle }}
                            >
                              <img src={msg.imageUrl} alt="Imagen" className="max-h-[200px] w-auto object-contain block" />
                            </div>
                          )}
                          {msg.text && (
                            <div
                              className="whitespace-pre-wrap break-words leading-snug"
                              style={{ fontSize: `${fontPx}px`, color: palette.textPrimary }}
                            >
                              {msg.text}
                            </div>
                          )}
                        </div>
                      </div>
                    );
                  }

                  const isBubbles = layoutStyle === 1;
                  return (
                    <div
                      key={`${msg.msgId}-${idx}`}
                      className={`flex items-start gap-2 px-2 ${padPy} ${
                        msg.isOwn && isBubbles ? 'justify-end' : 'justify-start'
                      }`}
                    >
                      {activeSettings.showAvatarsInChat && !(msg.isOwn && isBubbles) && (
                        <div
                          className="w-7.5 h-7.5 rounded-full flex items-center justify-center shrink-0 mt-0.5"
                          style={{
                            background: palette.bgSurface,
                            border: `1px solid ${palette.borderSubtle}`,
                            color: palette.accent,
                          }}
                        >
                          <User className="w-4 h-4" />
                        </div>
                      )}

                      <div
                        className="group max-w-[74%] px-3 py-2 transition"
                        style={{
                          borderRadius: isBubbles ? radiusCss : '6px',
                          background: !isBubbles
                            ? 'transparent'
                            : msg.isOwn
                              ? palette.ownBubbleBg
                              : palette.bgSurface,
                          border: isBubbles
                            ? `1px solid ${msg.isOwn ? palette.ownBubbleBorder : palette.borderSubtle}`
                            : '1px solid transparent',
                        }}
                      >
                        <div className="flex items-center gap-2 mb-1">
                          <span
                            className="text-xs font-bold"
                            style={{ color: msg.isOwn ? palette.accent : palette.textPrimary }}
                          >
                            {msg.sender}
                          </span>
                          {msg.timestamp && (
                            <span className="text-[11px]" style={{ color: palette.textMuted }}>
                              {msg.timestamp}
                            </span>
                          )}
                          {msg.isEdited && (
                            <span className="text-[10px] italic" style={{ color: palette.textMuted }}>
                              (editado)
                            </span>
                          )}
                          <span className="flex-1" />
                          {actionToolbar}
                        </div>

                        {msg.imageUrl && (
                          <div
                            onClick={(e) => {
                              e.stopPropagation();
                              showNotice('Imagen adjunta en la conversación.');
                            }}
                            className="mt-1 rounded-md overflow-hidden border max-w-[300px]"
                            style={{
                              background: palette.bgBase,
                              borderColor: palette.borderSubtle,
                            }}
                          >
                            <img
                              src={msg.imageUrl}
                              alt="Imagen enviada"
                              className="max-h-[200px] w-auto object-contain block"
                            />
                          </div>
                        )}

                        {msg.text && (
                          <div
                            className="whitespace-pre-wrap break-words leading-snug"
                            style={{
                              fontSize: `${fontPx}px`,
                              color: palette.textPrimary,
                            }}
                          >
                            {msg.text}
                          </div>
                        )}

                        {msg.linkUrl && !msg.imageUrl && (
                          <div className="mt-1.5 inline-flex">
                            <span
                              onClick={(e) => {
                                e.stopPropagation();
                                showNotice(`Enlace: ${msg.linkUrl}`);
                              }}
                              className="inline-flex items-center gap-1.5 px-2 py-1 rounded text-xs font-semibold"
                              style={{
                                background: palette.bgSurfaceAlt,
                                color: palette.accent,
                                border: `1px solid ${palette.borderSubtle}`,
                              }}
                            >
                              <LinkIcon className="w-3.5 h-3.5" />
                              <span className="truncate max-w-[240px]">{msg.linkUrl}</span>
                            </span>
                          </div>
                        )}
                      </div>
                    </div>
                  );
                })
              )}
              <div ref={chatBottomRef} />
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

            {/* Popover Adjuntos */}
            {showAttachMenu && (
              <div className="px-4 pb-1.5">
                <div
                  className="w-68 p-1.5 rounded-lg flex flex-col gap-0.5 shadow-lg"
                  style={{
                    background: palette.bgSurface,
                    border: `1px solid ${palette.borderStrong}`,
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
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs font-semibold text-left cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <ImageIcon className="w-3.5 h-3.5" style={{ color: palette.accent }} />
                    <span>Enviar imagen al chat...</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setShowAttachMenu(false);
                      simulateSendFile('Reporte_Red_LAN.pdf');
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <FileText className="w-3.5 h-3.5" />
                    <span>Enviar archivo(s)...</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setShowAttachMenu(false);
                      simulateSendFile('Carpeta_Compartida.zip');
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <Folder className="w-3.5 h-3.5" />
                    <span>Enviar carpeta...</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setShowAttachMenu(false);
                      simulateSendFile('Captura_Pantalla.bmp');
                    }}
                    className="h-8 px-2 rounded flex items-center gap-2 text-xs text-left cursor-pointer"
                    style={{ color: palette.textPrimary }}
                  >
                    <Camera className="w-3.5 h-3.5" />
                    <span>Pegar captura (Portapapeles)</span>
                  </button>
                </div>
              </div>
            )}

            {/* Popover Emojis Categorizado + botón Win+. */}
            {showEmojiPicker && (
              <div className="px-4 pb-1.5">
                <div
                  className="w-[340px] max-w-full p-2 rounded-lg flex flex-col gap-2 shadow-lg"
                  style={{
                    background: palette.bgSurface,
                    border: `1px solid ${palette.borderStrong}`,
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
              </div>
            )}

            {/* Barra de Entrada Multilínea Transparente */}
            <div className="px-3.5 pt-1 pb-3.5 shrink-0">
              <div
                className="px-2 py-1.5 rounded-lg flex items-center gap-1.5"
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
                    setShowEmojiPicker(false);
                    setShowAttachMenu((v) => !v);
                  }}
                  {...tipProps('Adjuntar imagen, archivo o carpeta')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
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
                    setShowEmojiPicker((v) => !v);
                  }}
                  {...tipProps('Insertar emoji')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0 transition-all duration-150 hover:scale-105"
                  style={{
                    background: showEmojiPicker ? palette.bgSelected : 'transparent',
                    color: showEmojiPicker ? palette.accent : palette.textPrimary,
                  }}
                >
                  <Smile className="w-4.5 h-4.5" />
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
                        ? `Mensaje PRIVADO para ${privateTargetNick} (Enter envía)...`
                        : `Mensaje para ${activeChannel} (Enter envía, Shift+Enter salto)...`
                  }
                  className="flex-1 bg-transparent outline-none resize-none py-1.5 px-1 leading-snug"
                  style={{
                    fontSize: `${fontPx}px`,
                    color: palette.textPrimary,
                  }}
                />

                <button
                  type="button"
                  disabled={!draftText.trim()}
                  onClick={() => {
                    handleSendInput(draftText);
                    setDraftText('');
                    setShowAttachMenu(false);
                    setShowEmojiPicker(false);
                  }}
                  {...tipProps(editingMsg ? 'Guardar mensaje editado' : 'Enviar mensaje')}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer shrink-0 disabled:opacity-40 transition-all duration-150 hover:scale-105"
                  style={{
                    background: draftText.trim() ? palette.accent : 'transparent',
                    color: draftText.trim() ? palette.accentFg : palette.textPrimary,
                  }}
                >
                  {editingMsg ? <Check className="w-4 h-4" /> : <Send className="w-4 h-4" />}
                </button>
              </div>
            </div>
          </main>

          {/* 3) PANEL DERECHO (DETALLES / TRANSFERENCIAS) */}
          {showDetailsPanel && (
            <aside
              className="h-full shrink-0 flex flex-col p-3 gap-3 overflow-hidden"
              style={{
                width: `${panelWidth}px`,
                background: palette.bgSidebar,
                borderLeft: `1px solid ${palette.borderSubtle}`,
              }}
            >
              {/* Tabs Segmentados */}
              <div className="flex items-center gap-2">
                <div
                  className="flex-1 h-8.5 p-[3px] rounded-md flex gap-[3px]"
                  style={{
                    background: palette.bgBase,
                    border: `1px solid ${palette.borderSubtle}`,
                  }}
                >
                  <button
                    type="button"
                    onClick={() => setDetailsTab(0)}
                    className={`flex-1 rounded text-xs cursor-pointer ${
                      detailsTab === 0 ? 'font-semibold' : 'font-medium'
                    }`}
                    style={{
                      background: detailsTab === 0 ? palette.bgSurface : 'transparent',
                      color: detailsTab === 0 ? palette.textPrimary : palette.textSecondary,
                    }}
                  >
                    Detalles
                  </button>
                  <button
                    type="button"
                    onClick={() => setDetailsTab(1)}
                    className={`flex-1 rounded text-xs cursor-pointer ${
                      detailsTab === 1 ? 'font-semibold' : 'font-medium'
                    }`}
                    style={{
                      background: detailsTab === 1 ? palette.bgSurface : 'transparent',
                      color: detailsTab === 1 ? palette.textPrimary : palette.textSecondary,
                    }}
                  >
                    Transferencias ({transfers.length})
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => setShowDetailsPanel(false)}
                  className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer"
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
                        <div
                          className="relative w-11 h-11 rounded-full flex items-center justify-center shrink-0"
                          style={{
                            background: palette.bgSelected,
                            border: `1px solid ${palette.borderStrong}`,
                            color: palette.accent,
                          }}
                        >
                          <User className="w-5.5 h-5.5" />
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
                <div className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-2">
                  {transfers.length > 0 && (
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="text-[11px] font-semibold"
                        style={{ color: palette.textMuted }}
                      >
                        Recibidos y enviados ({transfers.length})
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setTransfers((prev) => prev.filter((x) => x.isActive));
                          showNotice('Transferencias finalizadas limpiadas.');
                        }}
                        className="h-7 px-2.5 rounded text-xs font-medium cursor-pointer"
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
                      className="p-4 rounded-lg text-center flex flex-col items-center gap-2"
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
                    transfers.map((tr) => (
                      <div
                        key={tr.transferId}
                        className="p-3 rounded-lg flex flex-col gap-2"
                        style={{
                          background: palette.bgSurface,
                          border: `1px solid ${
                            tr.pendingDecision ? palette.accent : palette.borderSubtle
                          }`,
                        }}
                      >
                        <div className="flex items-start gap-2">
                          <FileText
                            className="w-4 h-4 shrink-0 mt-0.5"
                            style={{ color: palette.accent }}
                          />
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
                              onClick={() =>
                                setTransfers((prev) =>
                                  prev.filter((x) => x.transferId !== tr.transferId),
                                )
                              }
                              className="w-6 h-6 rounded flex items-center justify-center cursor-pointer shrink-0"
                              style={{ color: palette.textSecondary }}
                              title="Quitar de la lista"
                            >
                              <X className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>

                        <div
                          className="h-1.5 rounded-full overflow-hidden"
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

                        {(tr.pendingDecision || tr.isActive) && (
                          <div className="flex gap-1.5">
                            {tr.pendingDecision && (
                              <>
                                <button
                                  type="button"
                                  onClick={() =>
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
                                    )
                                  }
                                  className="flex-1 h-7 rounded text-xs font-semibold cursor-pointer"
                                  style={{ background: palette.accent, color: palette.accentFg }}
                                >
                                  Aceptar
                                </button>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setTransfers((prev) =>
                                      prev.filter((x) => x.transferId !== tr.transferId),
                                    )
                                  }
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
                                  onClick={() =>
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
                                    )
                                  }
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
                                  onClick={() =>
                                    setTransfers((prev) =>
                                      prev.filter((x) => x.transferId !== tr.transferId),
                                    )
                                  }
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
                    ))
                  )}
                </div>
              )}
            </aside>
          )}

          {/* Menú Contextual Flotante */}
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
                  background: palette.bgBase,
                  border: `1px solid ${palette.borderStrong}`,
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
                    setShowDetailsPanel(true);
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

          {/* Modal Reenviar Mensaje */}
          {forwardMsg && (
            <div
              className="fixed inset-0 z-50 flex items-center justify-center p-4"
              style={{ background: 'rgba(0,0,0,0.55)' }}
              onClick={() => setForwardMsg(null)}
            >
              <div
                onClick={(e) => e.stopPropagation()}
                className="w-full max-w-sm rounded-xl p-4 flex flex-col gap-3 shadow-2xl"
                style={{
                  background: palette.bgBase,
                  border: `1px solid ${palette.borderStrong}`,
                  maxHeight: '80vh',
                }}
              >
                <div className="flex items-center gap-2">
                  <Forward className="w-4 h-4" style={{ color: palette.accent }} />
                  <span className="text-sm font-bold flex-1" style={{ color: palette.textPrimary }}>
                    Reenviar mensaje
                  </span>
                  <button
                    type="button"
                    onClick={() => setForwardMsg(null)}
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
                    De: {forwardMsg.sender}
                  </div>
                  <div className="break-words" style={{ color: palette.textSecondary }}>
                    {forwardMsg.text || forwardMsg.linkUrl || 'Imagen adjunta'}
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
        /* VISTA DE CONFIGURACIÓN COMPLETA */
        <div className="flex-1 min-h-0 p-4.5 flex flex-col gap-3.5 overflow-hidden">
          <div className="flex items-center gap-3 shrink-0">
            <button
              type="button"
              onClick={() => setShowSettings(false)}
              className="w-8.5 h-8.5 rounded-md flex items-center justify-center cursor-pointer"
              style={{ color: palette.textPrimary }}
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
              className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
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
              className="h-8 px-3.5 rounded text-xs font-semibold cursor-pointer"
              style={{
                background: palette.accent,
                color: palette.accentFg,
              }}
            >
              Guardar cambios
            </button>
          </div>

          {/* TabWidget Fluent */}
          <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
            <div className="flex items-end gap-1 overflow-x-auto shrink-0">
              {SETTINGS_TABS.map((title, idx) => {
                const active = settingsTab === idx;
                return (
                  <button
                    key={title}
                    type="button"
                    onClick={() => setSettingsTab(idx)}
                    className="px-3.5 py-2 rounded-t-md text-xs font-semibold whitespace-nowrap cursor-pointer"
                    style={{
                      background: active ? palette.bgSurface : 'transparent',
                      color: active ? palette.textPrimary : palette.textSecondary,
                      borderTop: active
                        ? `1px solid ${palette.borderSubtle}`
                        : '1px solid transparent',
                      borderLeft: active
                        ? `1px solid ${palette.borderSubtle}`
                        : '1px solid transparent',
                      borderRight: active
                        ? `1px solid ${palette.borderSubtle}`
                        : '1px solid transparent',
                    }}
                  >
                    {title}
                  </button>
                );
              })}
            </div>

            <div
              className="flex-1 min-h-0 overflow-y-auto p-4 rounded-b-lg rounded-tr-lg flex flex-col gap-3"
              style={{
                background: palette.bgSurface,
                border: `1px solid ${palette.borderSubtle}`,
              }}
            >
              {settingsTab === 0 && (
                <>
                  <SettingRow label="Nickname:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <input
                      type="text"
                      value={draftSettings.nickname}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, nickname: e.target.value }))
                      }
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="w-9.5 h-9.5 rounded-full flex items-center justify-center overflow-hidden shrink-0"
                      style={{ background: palette.accent, color: palette.accentFg }}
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
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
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
                        className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                  <div className="flex items-center gap-2.5">
                    <span className="text-xs flex-1 break-all" style={{ color: palette.textMuted }}>
                      PeerId público: dbc1f23527498f45a09d2c8819e4b30199f2c771
                    </span>
                    <button
                      type="button"
                      onClick={() => showNotice('PeerId público copiado.')}
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Copiar PeerId
                    </button>
                  </div>
                  <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                  <div className="flex items-center gap-2.5 flex-wrap">
                    <span className="text-xs flex-1 break-all" style={{ color: palette.textMuted }}>
                      Log de depuración (errores desarrollo): E:\LanEco\data\profiles\nodo2\logs\laneco-debug.log
                    </span>
                    <button
                      type="button"
                      onClick={() => setShowDebugLogModal(true)}
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer shrink-0"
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
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer shrink-0"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Exportar log...
                    </button>
                  </div>
                </>
              )}

              {settingsTab === 1 && (
                <>
                  <SettingRow label="Puerto QUIC/UDP:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <input
                      type="text"
                      value={draftSettings.quicPort}
                      onChange={(e) =>
                        setDraftSettings((s) => ({ ...s, quicPort: e.target.value }))
                      }
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none cursor-pointer"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                </>
              )}

              {settingsTab === 2 && (
                <>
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="h-8 px-3 rounded text-xs font-semibold cursor-pointer shrink-0"
                      style={{ background: palette.accent, color: palette.accentFg }}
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
                  {[
                    { key: 'sndPublicEnabled' as const, label: 'Sonido msg público' },
                    { key: 'sndPrivateEnabled' as const, label: 'Sonido msg privado' },
                    { key: 'sndFileEnabled' as const, label: 'Sonido archivo' },
                    { key: 'sndPresenceEnabled' as const, label: 'Sonido conexión/desc.' },
                    { key: 'sndNudgeEnabled' as const, label: 'Sonido zumbido' },
                    { key: 'sndMassEnabled' as const, label: 'Sonido aviso masivo' },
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
                        className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                        style={{
                          background: palette.bgInput,
                          color: palette.textPrimary,
                          border: `1px solid ${palette.borderSubtle}`,
                        }}
                      />
                      <button
                        type="button"
                        onClick={() => showNotice('Selector de archivo WAV nativo.')}
                        className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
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
                </>
              )}

              {settingsTab === 3 && (
                <>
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                  </SettingRow>
                  <div className="h-[1px]" style={{ background: palette.borderSubtle }} />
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
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Limpiar verificados
                    </button>
                  </div>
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
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
                      style={{
                        background: palette.bgControl,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    >
                      Desbloquear todos
                    </button>
                  </div>
                </>
              )}

              {settingsTab === 4 && (
                <>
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
                      style={{
                        background: palette.bgInput,
                        color: palette.textPrimary,
                        border: `1px solid ${palette.borderSubtle}`,
                      }}
                    />
                    <button
                      type="button"
                      onClick={() => showNotice('Selector de carpeta nativo.')}
                      className="h-8 px-3 rounded text-xs font-medium cursor-pointer"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                  <SettingRow label="Tema de interfaz:" labelWidth={labelWidth} textColor={palette.textPrimary}>
                    <select
                      value={draftSettings.themeIndex}
                      onChange={(e) =>
                        setDraftSettings((s) => ({
                          ...s,
                          themeIndex: Number(e.target.value),
                        }))
                      }
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                            className="h-7 px-2.5 rounded text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                      className="flex-1 h-8 px-2.5 rounded text-xs outline-none"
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
                </>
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
