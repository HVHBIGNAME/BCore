import { initLanguage } from './language.js';

const language = document.querySelector('#language');
const image = document.querySelector('picture img');
const labels = [...document.querySelectorAll('[data-text]')];

const copy = {
  ru: {
    ...Object.fromEntries(labels.map(el => [el.dataset.text, el.textContent])),
    alt: image.alt,
  },
  en: {
    intro: 'Start BCore. Look for the dashboard address in the server console on the line marked',
    local: 'If the server runs on this computer with default settings, open:',
    warning: 'The dashboard has no password or TLS. Limit access to this computer or a trusted network.',
    api: 'Address settings and API reference',
    example: 'Dashboard screenshots', desktop: 'Desktop', mobile: 'Mobile',
    privacy: 'This page never requests your player list or world statistics.',
    alt: 'Dashboard showing 20 TPS and two players online.',
  },
  uk: {
    intro: 'Запустіть BCore. Адресу панелі вказано в консолі сервера в рядку',
    local: 'Якщо сервер працює на цьому комп’ютері зі стандартними налаштуваннями, відкрийте:',
    warning: 'Панель не має пароля й не використовує TLS. Дозволяйте доступ лише з цього комп’ютера або з довіреної мережі.',
    api: 'Налаштування адреси та опис API',
    example: 'Знімки панелі', desktop: 'Комп’ютер', mobile: 'Телефон',
    privacy: 'Ця сторінка не запитує список гравців чи статистику вашого світу.',
    alt: 'Панель: 20 TPS, два гравці онлайн.',
  },
  de: {
    intro: 'Starte BCore. Die Adresse findest du in der Serverkonsole in der Zeile mit',
    local: 'Läuft der Server auf diesem Computer mit den Standardeinstellungen, öffne:',
    warning: 'Das Dashboard verwendet weder Passwort noch TLS. Beschränke den Zugriff auf diesen Computer oder ein vertrauenswürdiges Netzwerk.',
    api: 'Adresse konfigurieren und API nachschlagen',
    example: 'Screenshots', desktop: 'Desktop', mobile: 'Mobil',
    privacy: 'Diese Seite ruft weder die Spielerliste noch die Statistiken deiner Welt ab.',
    alt: 'Dashboard mit 20 TPS und zwei Spielern online.',
  },
  es: {
    intro: 'Inicia BCore. Busca la dirección del panel en la consola del servidor, en la línea que dice',
    local: 'Si el servidor se ejecuta en este equipo con la configuración predeterminada, abre:',
    warning: 'El panel no usa contraseña ni TLS. Limita el acceso a este equipo o a una red de confianza.',
    api: 'Configuración de la dirección y referencia de la API',
    example: 'Capturas del panel', desktop: 'Escritorio', mobile: 'Móvil',
    privacy: 'Esta página no solicita la lista de jugadores ni las estadísticas de tu mundo.',
    alt: 'Panel con 20 TPS y dos jugadores en línea.',
  },
  fr: {
    intro: 'Lancez BCore. Dans la console du serveur, cherchez l’adresse du tableau de bord à la ligne indiquant',
    local: 'Si le serveur fonctionne sur cet ordinateur avec les paramètres par défaut, ouvrez :',
    warning: 'Le tableau de bord n’utilise ni mot de passe ni TLS. Limitez l’accès à cet ordinateur ou à un réseau de confiance.',
    api: 'Configuration de l’adresse et documentation de l’API',
    example: 'Captures d’écran', desktop: 'Ordinateur', mobile: 'Mobile',
    privacy: 'Cette page ne demande ni la liste des joueurs ni les statistiques de votre monde.',
    alt: 'Tableau de bord affichant 20 TPS et deux joueurs en ligne.',
  },
  pt: {
    intro: 'Inicie o BCore. Procure o endereço do painel no console do servidor, na linha que contém',
    local: 'Se o servidor estiver neste computador com as configurações padrão, abra:',
    warning: 'O painel não usa senha nem TLS. Restrinja o acesso a este computador ou a uma rede confiável.',
    api: 'Configuração do endereço e documentação da API',
    example: 'Capturas do painel', desktop: 'Computador', mobile: 'Celular',
    privacy: 'Esta página não solicita a lista de jogadores nem as estatísticas do seu mundo.',
    alt: 'Painel com 20 TPS e dois jogadores online.',
  },
  zh: {
    intro: '启动 BCore。在服务器控制台中，面板地址位于带有以下标记的行中：',
    local: '如果服务器在本机上使用默认设置运行，请打开：',
    warning: '面板未设置密码，也未使用 TLS。请仅允许本机或受信任的网络访问。',
    api: '地址设置与 API 文档',
    example: '面板截图', desktop: '桌面版', mobile: '手机版',
    privacy: '此页面不会请求玩家列表或世界统计数据。',
    alt: '面板显示 20 TPS，2 名玩家在线。',
  },
  ja: {
    intro: 'BCore を起動します。サーバーコンソールで次の文字列を含む行にパネルのアドレスが表示されます：',
    local: 'このパソコンでサーバーを既定の設定で実行している場合は、次のリンクを開いてください。',
    warning: 'パネルはパスワードも TLS も使用しません。アクセスはこのパソコンまたは信頼できるネットワークに限定してください。',
    api: 'アドレスの設定と API リファレンス',
    example: 'パネルの表示例', desktop: 'パソコン', mobile: 'スマートフォン',
    privacy: 'このページはプレイヤー一覧やワールドの統計情報を取得しません。',
    alt: '20 TPS、オンラインのプレイヤーが 2 人と表示されたパネル。',
  },
  pl: {
    intro: 'Uruchom BCore. Adres panelu znajdziesz w konsoli serwera w wierszu oznaczonym',
    local: 'Jeśli serwer działa na tym komputerze z ustawieniami domyślnymi, otwórz:',
    warning: 'Panel nie używa hasła ani TLS. Ogranicz dostęp do tego komputera lub zaufanej sieci.',
    api: 'Konfiguracja adresu i dokumentacja API',
    example: 'Zrzuty ekranu', desktop: 'Komputer', mobile: 'Telefon',
    privacy: 'Ta strona nie pobiera listy graczy ani statystyk twojego świata.',
    alt: 'Panel pokazujący 20 TPS i dwóch graczy online.',
  },
  tr: {
    intro: 'BCore’u başlatın. Panel adresi için sunucu konsolunda şu ifadeyi içeren satırı bulun:',
    local: 'Sunucu bu bilgisayarda varsayılan ayarlarla çalışıyorsa şu adresi açın:',
    warning: 'Panel parola veya TLS kullanmaz. Erişimi bu bilgisayarla veya güvenilir bir ağla sınırlayın.',
    api: 'Adres ayarları ve API belgeleri',
    example: 'Panel görüntüleri', desktop: 'Masaüstü', mobile: 'Mobil',
    privacy: 'Bu sayfa oyuncu listesini veya dünyanızın istatistiklerini istemez.',
    alt: '20 TPS ve iki çevrimiçi oyuncu gösteren panel.',
  },
};

initLanguage((lang, strings) => {
  const text = copy[lang] ?? copy.en;
  document.title = `BCore · ${strings.dashboard}`;
  language.hidden = false;
  image.alt = text.alt;
  for (const el of labels) el.textContent = text[el.dataset.text];
});
