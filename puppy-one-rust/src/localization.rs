//! Session-only projection of production catalogs, not another translation
//! authority or a replacement for the product's persisted locale service.
//!
//! Messages use the ICU subset that the product catalogs actually contain:
//! `{arg}`, `{arg, number}`, `{arg, plural, =N {…} one {…} other {…}}` with `#`
//! and `{arg, select, key {…} other {…}}`.
use serde_json::Value;
use std::sync::OnceLock;

fn data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data: Value = serde_json::from_str(include_str!("../assets/locales.json"))
            .expect("generated catalogs");
        // Copy ahead of the v0.4.4 pin, each projected from one qubits commit
        // with per-file SHA-256 hashes: CloudSignInDialog
        // (`tools/import-sign-in-explainer.py`), first run's moments
        // (`tools/import-onboarding-value.py`), Projects Home
        // (`tools/import-onboarding-home.py`), Cloud Computer Screen
        // (`tools/import-cloud-computer-screen.py`), Computer Mode
        // (`tools/import-computer-mode.py`) and the HTML visual editor's
        // block and link controls (`tools/import-html-visual-copy.py`).
        let ahead = [
            include_str!("../assets/sign-in-explainer.json"),
            include_str!("../assets/onboarding-value.json"),
            include_str!("../assets/onboarding-home.json"),
            include_str!("../assets/cloud-computer-screen.json"),
            include_str!("../assets/computer-mode.json"),
            include_str!("../assets/html-visual-copy.json"),
        ]
        .map(|source| serde_json::from_str::<Value>(source).expect("catalog ahead of the pin"));
        for (locale, messages) in ahead.iter().flat_map(|a| a["locales"].as_object().unwrap()) {
            data["catalogs"][locale]
                .as_object_mut()
                .unwrap()
                .extend(messages.as_object().unwrap().clone());
        }
        data
    })
}

/// Native-only messages for capabilities the product does not have; product
/// catalogs always take precedence.
fn native() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data: Value = serde_json::from_str(include_str!("../assets/native-locales.json"))
            .expect("native catalogs");
        for raw in [
            DOCUMENT_RECONCILE_MESSAGES,
            CROSS_PLATFORM_MESSAGES,
            CLOUD_AGENT_MESSAGES,
            ISOLATED_AGENT_SANDBOXES_MESSAGES,
            HIDDEN_HEADER_MESSAGES,
            HOME_SPACE_LAYOUT_MESSAGES,
            LEFT_SIDEBAR_FEATURE_MESSAGES,
            ADE_NEW_MACHINE_MESSAGES,
            LAUNCHER_L1_MESSAGES,
            CLOUD_HEADER_TOOLS_MESSAGES,
            CLOUD_AUTH_ERROR_MESSAGES,
            PUPPY_TWO_AGENT_VIEW_MESSAGES,
            SPACE_LIVERY_MESSAGES,
            ADE_FILES_BROWSER_MESSAGES,
            SETTINGS_LAYOUT_MESSAGES,
        ] {
            let extra: Value = serde_json::from_str(raw).expect("native extension catalogs");
            let extra_obj = extra.as_object().unwrap();
            let en_fallback = extra_obj.get("en").and_then(Value::as_object);
            if let Some(catalogs) = data["catalogs"].as_object_mut() {
                for (locale, catalog) in catalogs.iter_mut() {
                    if let Some(target) = catalog.as_object_mut()
                        && let Some(messages) = extra_obj
                            .get(locale)
                            .and_then(Value::as_object)
                            .or(en_fallback)
                    {
                        target.extend(messages.clone());
                    }
                }
            }
        }
        data
    })
}

/// Settings' directory, Agents first (`settings-ade-first/v1.2.html`): its
/// group headings, the short names of its first rows, and Appearance's two
/// view groups.
const SETTINGS_LAYOUT_MESSAGES: &str = r#"{
  "en": {
    "settings.nav.agents": "Agents",
    "settings.nav.models": "Models",
    "settings.nav.computers": "Computers",
    "settings.nav.app": "App",
    "settings.nav.filesGit": "Files & Git",
    "settings.nav.files": "Files",
    "settings.appearance.adeSidebar": "ADE sidebar",
    "settings.appearance.ideWindow": "IDE window"
  },
  "zh-Hans": {
    "settings.nav.agents": "Agent",
    "settings.nav.models": "模型",
    "settings.nav.computers": "电脑",
    "settings.nav.app": "应用",
    "settings.nav.filesGit": "文件与 Git",
    "settings.nav.files": "文件",
    "settings.appearance.adeSidebar": "ADE 侧栏",
    "settings.appearance.ideWindow": "IDE 窗口"
  }
}"#;

/// Localized copy for the ADE View right-sidebar Finder-style 3-view `Files` browser.
const ADE_FILES_BROWSER_MESSAGES: &str = r#"{
  "en": {
    "ade.files.back": "Back",
    "ade.files.forward": "Forward",
    "ade.files.view.icons": "Icons",
    "ade.files.view.list": "List",
    "ade.files.view.outline": "Outline",
    "ade.files.search": "Filter files",
    "ade.files.searchPlaceholder": "Filter current folder…",
    "ade.files.col.name": "Name",
    "ade.files.col.modified": "Date Modified",
    "ade.files.col.size": "Size",
    "ade.files.today": "Today",
    "ade.files.yesterday": "Yesterday",
    "ade.files.itemCount": "{count, plural, one {# item} other {# items}}",
    "ade.files.loading": "Loading folder…",
    "ade.files.emptyFolder": "This folder is empty",
    "ade.files.noMatches": "No matching files",
    "ade.files.uploadFiles": "Upload files",
    "ade.files.importFiles": "Import files",
    "ade.files.connectAgent": "Connect an agent",
    "ade.files.dropHint": "Or drop files here",
    "ade.switch.connectingMachine": "Connecting to {machine}…"
  },
  "zh-CN": {
    "ade.files.back": "返回",
    "ade.files.forward": "前进",
    "ade.files.view.icons": "图标",
    "ade.files.view.list": "列表",
    "ade.files.view.outline": "树形",
    "ade.files.search": "筛选文件",
    "ade.files.searchPlaceholder": "筛选当前文件夹…",
    "ade.files.col.name": "名称",
    "ade.files.col.modified": "修改日期",
    "ade.files.col.size": "大小",
    "ade.files.today": "今天",
    "ade.files.yesterday": "昨天",
    "ade.files.itemCount": "{count} 项",
    "ade.files.loading": "正在加载文件夹…",
    "ade.files.emptyFolder": "此文件夹为空",
    "ade.files.noMatches": "没有匹配的文件",
    "ade.files.uploadFiles": "上传文件",
    "ade.files.importFiles": "导入文件",
    "ade.files.connectAgent": "接入外部 Agent",
    "ade.files.dropHint": "或拖入文件",
    "ade.switch.connectingMachine": "正在连接 {machine}…"
  },
  "zh-TW": {
    "ade.files.back": "返回",
    "ade.files.forward": "前進",
    "ade.files.view.icons": "圖示",
    "ade.files.view.list": "列表",
    "ade.files.view.outline": "樹狀",
    "ade.files.search": "篩選檔案",
    "ade.files.searchPlaceholder": "篩選目前資料夾…",
    "ade.files.col.name": "名稱",
    "ade.files.col.modified": "修改日期",
    "ade.files.col.size": "大小",
    "ade.files.today": "今天",
    "ade.files.yesterday": "昨天",
    "ade.files.itemCount": "{count} 個項目",
    "ade.files.loading": "正在載入資料夾…",
    "ade.files.emptyFolder": "此資料夾為空",
    "ade.files.noMatches": "沒有符合的檔案",
    "ade.files.uploadFiles": "上傳檔案",
    "ade.files.importFiles": "匯入檔案",
    "ade.files.connectAgent": "接入外部 Agent",
    "ade.files.dropHint": "或拖入檔案",
    "ade.switch.connectingMachine": "正在連線到 {machine}…"
  },
  "ja": {
    "ade.files.back": "戻る",
    "ade.files.forward": "進む",
    "ade.files.view.icons": "アイコン",
    "ade.files.view.list": "リスト",
    "ade.files.view.outline": "ツリー",
    "ade.files.search": "ファイルを絞り込む",
    "ade.files.searchPlaceholder": "現在のフォルダを絞り込む…",
    "ade.files.col.name": "名前",
    "ade.files.col.modified": "変更日",
    "ade.files.col.size": "サイズ",
    "ade.files.today": "今日",
    "ade.files.yesterday": "昨日",
    "ade.files.itemCount": "{count} 項目",
    "ade.files.loading": "フォルダを読み込み中…",
    "ade.files.emptyFolder": "このフォルダは空です",
    "ade.files.noMatches": "一致するファイルがありません",
    "ade.files.uploadFiles": "ファイルをアップロード",
    "ade.files.importFiles": "ファイルをインポート",
    "ade.files.connectAgent": "外部エージェントを接続",
    "ade.files.dropHint": "またはファイルをドロップ",
    "ade.switch.connectingMachine": "{machine} に接続中…"
  },
  "ko": {
    "ade.files.back": "뒤로",
    "ade.files.forward": "앞으로",
    "ade.files.view.icons": "아이콘",
    "ade.files.view.list": "목록",
    "ade.files.view.outline": "트리",
    "ade.files.search": "파일 필터",
    "ade.files.searchPlaceholder": "현재 폴더 필터링…",
    "ade.files.col.name": "이름",
    "ade.files.col.modified": "수정한 날짜",
    "ade.files.col.size": "크기",
    "ade.files.today": "오늘",
    "ade.files.yesterday": "어제",
    "ade.files.itemCount": "{count}개 항목",
    "ade.files.loading": "폴더 불러오는 중…",
    "ade.files.emptyFolder": "이 폴더가 비어 있습니다",
    "ade.files.noMatches": "일치하는 파일이 없습니다",
    "ade.files.uploadFiles": "파일 업로드",
    "ade.files.importFiles": "파일 가져오기",
    "ade.files.connectAgent": "외부 에이전트 연결",
    "ade.files.dropHint": "또는 파일을 끌어다 놓으세요",
    "ade.switch.connectingMachine": "{machine}에 연결 중…"
  },
  "de": {
    "ade.files.back": "Zurück",
    "ade.files.forward": "Vorwärts",
    "ade.files.view.icons": "Symbole",
    "ade.files.view.list": "Liste",
    "ade.files.view.outline": "Baum",
    "ade.files.search": "Dateien filtern",
    "ade.files.searchPlaceholder": "Aktuellen Ordner filtern…",
    "ade.files.col.name": "Name",
    "ade.files.col.modified": "Geändert",
    "ade.files.col.size": "Größe",
    "ade.files.today": "Heute",
    "ade.files.yesterday": "Gestern",
    "ade.files.itemCount": "{count, plural, one {# Objekt} other {# Objekte}}",
    "ade.files.loading": "Ordner wird geladen…",
    "ade.files.emptyFolder": "Dieser Ordner ist leer",
    "ade.files.noMatches": "Keine passenden Dateien",
    "ade.files.uploadFiles": "Dateien hochladen",
    "ade.files.importFiles": "Dateien importieren",
    "ade.files.connectAgent": "Agent verbinden",
    "ade.files.dropHint": "Oder Dateien hier ablegen",
    "ade.switch.connectingMachine": "Verbindung zu {machine} wird hergestellt…"
  },
  "es": {
    "ade.files.back": "Atrás",
    "ade.files.forward": "Adelante",
    "ade.files.view.icons": "Iconos",
    "ade.files.view.list": "Lista",
    "ade.files.view.outline": "Árbol",
    "ade.files.search": "Filtrar archivos",
    "ade.files.searchPlaceholder": "Filtrar carpeta actual…",
    "ade.files.col.name": "Nombre",
    "ade.files.col.modified": "Fecha de modificación",
    "ade.files.col.size": "Tamaño",
    "ade.files.today": "Hoy",
    "ade.files.yesterday": "Ayer",
    "ade.files.itemCount": "{count, plural, one {# elemento} other {# elementos}}",
    "ade.files.loading": "Cargando carpeta…",
    "ade.files.emptyFolder": "Esta carpeta está vacía",
    "ade.files.noMatches": "No hay archivos coincidentes",
    "ade.files.uploadFiles": "Subir archivos",
    "ade.files.importFiles": "Importar archivos",
    "ade.files.connectAgent": "Conectar un agente",
    "ade.files.dropHint": "O arrastra archivos aquí",
    "ade.switch.connectingMachine": "Conectando a {machine}…"
  },
  "fr": {
    "ade.files.back": "Précédent",
    "ade.files.forward": "Suivant",
    "ade.files.view.icons": "Icônes",
    "ade.files.view.list": "Liste",
    "ade.files.view.outline": "Arborescence",
    "ade.files.search": "Filtrer les fichiers",
    "ade.files.searchPlaceholder": "Filtrer le dossier actuel…",
    "ade.files.col.name": "Nom",
    "ade.files.col.modified": "Date de modification",
    "ade.files.col.size": "Taille",
    "ade.files.today": "Aujourd’hui",
    "ade.files.yesterday": "Hier",
    "ade.files.itemCount": "{count, plural, one {# élément} other {# éléments}}",
    "ade.files.loading": "Chargement du dossier…",
    "ade.files.emptyFolder": "Ce dossier est vide",
    "ade.files.noMatches": "Aucun fichier correspondant",
    "ade.files.uploadFiles": "Importer des fichiers",
    "ade.files.importFiles": "Importer des fichiers",
    "ade.files.connectAgent": "Connecter un agent",
    "ade.files.dropHint": "Ou déposez des fichiers ici",
    "ade.switch.connectingMachine": "Connexion à {machine}…"
  }
}"#;

/// Localized copy for Space Livery (涂装) and Cloud Computer collaborator presence.
const SPACE_LIVERY_MESSAGES: &str = r#"{
  "en": {
    "settings.space.livery.title": "Machine livery",
    "settings.space.livery.description": "Pick a pattern family for this Cloud Machine. Every project on this machine wears its own deterministic variation so you can tell at a glance which machine you are on.",
    "settings.space.livery.current": "Current look",
    "settings.space.livery.currentHint": "Shown on the workspace Header, ADE machine tray, machine badge, and place menu.",
    "settings.space.livery.reroll": "Reroll (same family)",
    "settings.space.livery.family.camo": "Camo",
    "settings.space.livery.family.stars": "Star map",
    "settings.space.livery.family.tartan": "Tartan",
    "settings.space.livery.family.topo": "Topo",
    "settings.space.livery.family.crackle": "Crackle",
    "settings.space.livery.family.signal": "Signal",
    "cloud.presence.onSpaceNow": "On {space} now",
    "cloud.presence.onlineCount": "{count} online",
    "cloud.presence.working": "Working",
    "cloud.presence.online": "Online now",
    "cloud.presence.viewing": "Viewing {path}",
    "cloud.presence.awayCount": "{count} away",
    "cloud.presence.you": "You",
    "cloud.presence.customizeLivery": "Customize livery…",
    "puppytwo.place.newCloudMachine": "New cloud machine…"
  },
  "zh-Hans": {
    "settings.space.livery.title": "云电脑涂装",
    "settings.space.livery.description": "为这台云电脑挑一个花纹家族。这台云电脑下的所有项目都会呈现独一无二的专属涂装，一眼就能分辨当前在哪台电脑上。",
    "settings.space.livery.current": "当前涂装",
    "settings.space.livery.currentHint": "会同步展示在顶栏、ADE 托盘、云电脑徽章与地点菜单中。",
    "settings.space.livery.reroll": "换一身（同一家族）",
    "settings.space.livery.family.camo": "迷彩",
    "settings.space.livery.family.stars": "星图",
    "settings.space.livery.family.tartan": "格纹",
    "settings.space.livery.family.topo": "等高线",
    "settings.space.livery.family.crackle": "冰裂",
    "settings.space.livery.family.signal": "声波",
    "cloud.presence.onSpaceNow": "此刻在「{space}」上",
    "cloud.presence.onlineCount": "{count} 人在线",
    "cloud.presence.working": "正在工作",
    "cloud.presence.online": "在线",
    "cloud.presence.viewing": "正在看 {path}",
    "cloud.presence.awayCount": "另有 {count} 人暂未在线",
    "cloud.presence.you": "你",
    "cloud.presence.customizeLivery": "更换空间涂装…",
    "puppytwo.place.newCloudMachine": "新建云端电脑…"
  },
  "ja": {
    "settings.space.livery.title": "スペースの装い",
    "settings.space.livery.description": "このスペースの柄ファミリーを選びます。このスペースの Cloud Computer は固有のバリエーションをまとい、どのコンピューターにいるか一目でわかります。",
    "settings.space.livery.current": "現在の装い",
    "settings.space.livery.currentHint": "ヘッダー、ADE プレイストレイ、スペースバッジ、プレイスメニューに表示されます。",
    "settings.space.livery.reroll": "別の柄にする（同じファミリー）",
    "settings.space.livery.family.camo": "迷彩",
    "settings.space.livery.family.stars": "星図",
    "settings.space.livery.family.tartan": "タータン",
    "settings.space.livery.family.topo": "等高線",
    "settings.space.livery.family.crackle": "貫入",
    "settings.space.livery.family.signal": "波形",
    "cloud.presence.onSpaceNow": "現在 {space} に参加中",
    "cloud.presence.onlineCount": "{count} 人がオンライン",
    "cloud.presence.working": "作業中",
    "cloud.presence.online": "オンライン",
    "cloud.presence.viewing": "{path} を閲覧中",
    "cloud.presence.awayCount": "ほか {count} 人が離席中",
    "cloud.presence.you": "あなた",
    "cloud.presence.customizeLivery": "装いを変更…",
    "puppytwo.place.newCloudMachine": "新しいクラウドマシン…"
  },
  "ko": {
    "settings.space.livery.title": "스페이스 도장",
    "settings.space.livery.description": "이 스페이스의 패턴 패밀리를 선택하세요. 이 스페이스의 Cloud Computer마다 고유한 변형이 적용되어 어느 컴퓨터에 있는지 한눈에 알 수 있습니다.",
    "settings.space.livery.current": "현재 모습",
    "settings.space.livery.currentHint": "헤더, ADE 위치 트레이, 스페이스 배지, 위치 메뉴에 표시됩니다.",
    "settings.space.livery.reroll": "다시 뽑기(같은 패밀리)",
    "settings.space.livery.family.camo": "카모",
    "settings.space.livery.family.stars": "성도",
    "settings.space.livery.family.tartan": "타탄",
    "settings.space.livery.family.topo": "등고선",
    "settings.space.livery.family.crackle": "빙렬",
    "settings.space.livery.family.signal": "파형",
    "cloud.presence.onSpaceNow": "지금 {space}에 접속 중",
    "cloud.presence.onlineCount": "{count}명 온라인",
    "cloud.presence.working": "작업 중",
    "cloud.presence.online": "온라인",
    "cloud.presence.viewing": "{path} 보는 중",
    "cloud.presence.awayCount": "외 {count}명 자리 비움",
    "cloud.presence.you": "나",
    "cloud.presence.customizeLivery": "도장 변경…",
    "puppytwo.place.newCloudMachine": "새 클라우드 머신…"
  },
  "de": {
    "settings.space.livery.title": "Space-Design",
    "settings.space.livery.description": "Wähle eine Musterfamilie für diesen Space. Jeder Cloud Computer erhält eine eigene Variante, sodass du sofort erkennst, auf welchem Computer du arbeitest.",
    "settings.space.livery.current": "Aktuelles Design",
    "settings.space.livery.currentHint": "Erscheint in der Kopfzeile, der ADE-Ablage, im Space-Abzeichen und im Ortsmenü.",
    "settings.space.livery.reroll": "Neu mischen (gleiche Familie)",
    "settings.space.livery.family.camo": "Camo",
    "settings.space.livery.family.stars": "Sternkarte",
    "settings.space.livery.family.tartan": "Tartan",
    "settings.space.livery.family.topo": "Topo",
    "settings.space.livery.family.crackle": "Krakelee",
    "settings.space.livery.family.signal": "Signal",
    "cloud.presence.onSpaceNow": "Jetzt in {space}",
    "cloud.presence.onlineCount": "{count} online",
    "cloud.presence.working": "Aktiv",
    "cloud.presence.online": "Online",
    "cloud.presence.viewing": "Sieht {path}",
    "cloud.presence.awayCount": "{count} abwesend",
    "cloud.presence.you": "Du",
    "cloud.presence.customizeLivery": "Design anpassen…"
  },
  "es": {
    "settings.space.livery.title": "Librea del espacio",
    "settings.space.livery.description": "Elige una familia de patrones para este espacio. Cada Cloud Computer muestra su propia variación para reconocer de un vistazo en qué equipo estás.",
    "settings.space.livery.current": "Aspecto actual",
    "settings.space.livery.currentHint": "Se muestra en el encabezado, la bandeja de lugar de ADE, la insignia del espacio y el menú de lugares.",
    "settings.space.livery.reroll": "Cambiar variante (misma familia)",
    "settings.space.livery.family.camo": "Camo",
    "settings.space.livery.family.stars": "Estrellas",
    "settings.space.livery.family.tartan": "Tartán",
    "settings.space.livery.family.topo": "Topo",
    "settings.space.livery.family.crackle": "Craquelado",
    "settings.space.livery.family.signal": "Señal",
    "cloud.presence.onSpaceNow": "Ahora en {space}",
    "cloud.presence.onlineCount": "{count} en línea",
    "cloud.presence.working": "Trabajando",
    "cloud.presence.online": "En línea",
    "cloud.presence.viewing": "Viendo {path}",
    "cloud.presence.awayCount": "{count} ausentes",
    "cloud.presence.you": "Tú",
    "cloud.presence.customizeLivery": "Cambiar librea…"
  },
  "fr": {
    "settings.space.livery.title": "Livrée de l’espace",
    "settings.space.livery.description": "Choisissez une famille de motifs pour cet espace. Chaque Cloud Computer porte sa propre variation afin d’identifier d’un coup d’œil l’ordinateur utilisé.",
    "settings.space.livery.current": "Apparence actuelle",
    "settings.space.livery.currentHint": "Affichée dans l’en-tête, le plateau de lieu ADE, le badge d’espace et le menu des lieux.",
    "settings.space.livery.reroll": "Autre variante (même famille)",
    "settings.space.livery.family.camo": "Camo",
    "settings.space.livery.family.stars": "Carte du ciel",
    "settings.space.livery.family.tartan": "Tartan",
    "settings.space.livery.family.topo": "Topo",
    "settings.space.livery.family.crackle": "Craquelé",
    "settings.space.livery.family.signal": "Signal",
    "cloud.presence.onSpaceNow": "Sur {space} en ce moment",
    "cloud.presence.onlineCount": "{count} en ligne",
    "cloud.presence.working": "En cours",
    "cloud.presence.online": "En ligne",
    "cloud.presence.viewing": "Consulte {path}",
    "cloud.presence.awayCount": "{count} absents",
    "cloud.presence.you": "Vous",
    "cloud.presence.customizeLivery": "Changer de livrée…"
  },
  "pt-BR": {
    "settings.space.livery.title": "Pintura do espaço",
    "settings.space.livery.description": "Escolha uma família de padrões para este espaço. Cada Cloud Computer recebe sua própria variação para identificar de relance em qual computador você está.",
    "settings.space.livery.current": "Visual atual",
    "settings.space.livery.currentHint": "Exibido no cabeçalho, na bandeja de lugar do ADE, no selo do espaço e no menu de lugares.",
    "settings.space.livery.reroll": "Trocar variante (mesma família)",
    "settings.space.livery.family.camo": "Camo",
    "settings.space.livery.family.stars": "Estrelas",
    "settings.space.livery.family.tartan": "Tartan",
    "settings.space.livery.family.topo": "Topo",
    "settings.space.livery.family.crackle": "Craquelado",
    "settings.space.livery.family.signal": "Sinal",
    "cloud.presence.onSpaceNow": "Em {space} agora",
    "cloud.presence.onlineCount": "{count} online",
    "cloud.presence.working": "Trabalhando",
    "cloud.presence.online": "Online agora",
    "cloud.presence.viewing": "Vendo {path}",
    "cloud.presence.awayCount": "{count} ausentes",
    "cloud.presence.you": "Você",
    "cloud.presence.customizeLivery": "Alterar pintura…"
  }
}"#;

/// Localized copy for the Agent-first outer shell (left sessions sidebar,
/// right inspector drawer) and the IDE / ADE workspace views.
const PUPPY_TWO_AGENT_VIEW_MESSAGES: &str = r#"{
  "en": {
    "puppytwo.brand.name": "PuppyOne",
    "puppytwo.view.ide": "IDE View",
    "puppytwo.view.ade": "ADE View",
    "settings.experimental.groups.view": "View",
    "puppytwo.experimental.view.title": "Workspace",
    "puppytwo.launcher.title": "What do you want to do today?",
    "puppytwo.launcher.titleLocal": "What do you want to start on this computer?",
    "puppytwo.launcher.titleCloud": "What do you want to start in the cloud?",
    "puppytwo.launcher.switchToTerminal": "Switch to terminal",
    "puppytwo.sidebar.new": "New",
    "puppytwo.sidebar.createNew": "Create New",
    "puppytwo.sidebar.newThread": "New thread",
    "puppytwo.sidebar.threads": "Threads",
    "puppytwo.sidebar.recent": "Recent",
    "puppytwo.sidebar.projects": "Projects",
    "puppytwo.sidebar.noThreads": "Start a conversation with your agents",
    "puppytwo.sidebar.noProjects": "No projects yet",
    "puppytwo.sidebar.allProjects": "All projects",
    "puppytwo.sidebar.openFolder": "Open folder…",
    "puppytwo.sidebar.collapse": "Hide sidebar",
    "puppytwo.sidebar.expand": "Show sidebar",
    "puppytwo.inspector.files": "Files",
    "puppytwo.inspector.preview": "Preview",
    "puppytwo.inspector.screen": "Screen",
    "puppytwo.inspector.changes": "Changes",
    "puppytwo.inspector.history": "History",
    "puppytwo.inspector.close": "Close inspector",
    "puppytwo.inspector.expand": "Show right sidebar",
    "puppytwo.inspector.collapse": "Hide right sidebar",
    "puppytwo.inspector.showFiles": "Show files",
    "puppytwo.inspector.hideFiles": "Hide files",
    "puppytwo.inspector.showPreview": "Show preview",
    "puppytwo.inspector.hidePreview": "Hide preview",
    "puppytwo.inspector.noOpenFile": "Select a file from Files or an Agent message to preview or edit it here.",
    "puppytwo.inspector.browseFiles": "Browse files",
    "puppytwo.inspector.screenEmptyTitle": "No live screen for this folder",
    "puppytwo.inspector.screenEmptyDetail": "Publish to a Cloud Computer, or open a Computer Mode workspace, to view and control its live desktop beside your agents.",
    "puppytwo.inspector.publishToCloud": "Publish to Cloud",
    "puppytwo.inspector.cloudComputerSettings": "Cloud Computer settings",
    "shell.navigation.projectSettings": "Project settings",
    "puppytwo.inspector.settings": "Settings",
    "puppytwo.inspector.computerActions": "Computer actions",
    "puppytwo.inspector.statusRunning": "Running",
    "puppytwo.inspector.statusThisComputer": "This computer",
    "puppytwo.inspector.screenReady": "Ready",
    "puppytwo.inspector.screenLocked": "Plan required",
    "puppytwo.inspector.screenNotActivated": "Not activated",
    "puppytwo.inspector.screenUnavailable": "Not available",
    "puppytwo.inspector.activateScreen": "Activate Screen",
    "puppytwo.inspector.activatingScreen": "Activating Screen…",
    "puppytwo.inspector.unlockScreenTitle": "Unlock Cloud Screen",
    "puppytwo.inspector.activateScreenTitle": "Activate Screen",
    "puppytwo.inspector.activateScreenDetail": "Activate this Cloud Computer's live desktop to browse, preview, and work visually alongside your agents. Your workspace files stay intact.",
    "puppytwo.inspector.activateScreenPlanDetail": "Your Cloud Computer includes a built-in Linux desktop. Upgrade your plan or top up credits to view and control it live, and let your agents use it visually.",
    "puppytwo.inspector.connectingScreenTitle": "Connecting to this computer",
    "puppytwo.inspector.connectingThisComputer": "Connecting to this computer",
    "puppytwo.inspector.connectingScreenDetail": "Waiting for this Cloud Computer to finish starting before opening Screen.",
    "puppytwo.inspector.upgradeToEnableScreen": "Upgrade / Top up",
    "cloud.settings.computer.installing": "Activating Screen for this Cloud Computer (~15s). All workspace files are preserved.",
    "cloud.settings.computer.planRequired": "Upgrade your plan or top up credits to activate Cloud Computer Screen.",
    "cloud.settings.computer.workbenchBusy": "Agent tasks are currently running on this Cloud Computer. Wait for them to finish before activating Screen.",
    "cloud.catalog.projectLimitReached": "This space has reached its Cloud machine limit. Upgrade your plan or remove an existing machine to create another.",
    "puppytwo.inspector.fieldName": "Name",
    "puppytwo.inspector.fieldLooksLike": "Looks like",
    "puppytwo.inspector.fieldStatus": "Status",
    "puppytwo.inspector.fieldWorkspace": "Folder",
    "puppytwo.inspector.fieldFilesView": "Files view",
    "puppytwo.picker.searchModels": "Search models…",
    "puppytwo.picker.reasoning": "Reasoning",
    "puppytwo.picker.mode": "Mode",
    "puppytwo.picker.showMore": "Show more",
    "puppytwo.picker.loadingModels": "Loading models…",
    "puppytwo.picker.noMatchingModels": "No matching models",
    "puppytwo.picker.defaultModel": "Default",
    "puppytwo.picker.noReasoning": "{model} has no reasoning setting.",
    "puppytwo.picker.resetReasoning": "Back to {effort}",
    "puppytwo.picker.effortNone": "None",
    "puppytwo.picker.effortMinimal": "Minimal",
    "puppytwo.picker.effortLow": "Low",
    "puppytwo.picker.effortMedium": "Medium",
    "puppytwo.picker.effortHigh": "High",
    "puppytwo.picker.effortXhigh": "Extra high",
    "puppytwo.picker.effortMax": "Max",
    "cloud.personalAgent.personalQuota": "Personal quota",
    "cloud.personalAgent.managedCloud": "Managed cloud",
    "cloud.personalAgent.waking": "Step 1/2 · Starting Personal Agent VM ({phase})… Will check if {agent} is installed next.",
    "cloud.personalAgent.wakingPhase.queueing": "Queueing VM",
    "cloud.personalAgent.wakingPhase.allocating": "Allocating VM & booting image",
    "cloud.personalAgent.wakingPhase.mounting": "Mounting workspace",
    "cloud.personalAgent.wakingPhase.verifying": "Finalizing connection",
    "cloud.personalAgent.checking": "Checking Personal Agent VM status…",
    "cloud.personalAgent.discovering": "Step 2/2 · VM ready. Checking whether {agent} is installed…",
    "cloud.personalAgent.signInHint": "Authorize this Cloud Computer with its own independent {agent} OAuth session (separate from your local machine).",
    "cloud.personalAgent.expiredHint": "{agent} authorization on this Cloud Computer expired or was revoked. Sign in again to issue a fresh cloud session.",
    "cloud.personalAgent.signInButton": "Sign in with Browser",
    "cloud.personalAgent.signInDeviceButton": "Sign in with Device Code",
    "cloud.personalAgent.signInBrowserFallbackButton": "Sign in with Browser (PKCE)",
    "cloud.personalAgent.waitingAuth": "Complete sign-in in your browser. Credentials stay isolated inside this Cloud Computer.",
    "cloud.personalAgent.waitingDeviceCode": "Enter this one-time code on the verification page to explicitly approve this Cloud Computer:",
    "cloud.personalAgent.openVerifyPage": "Open Verification Page",
    "cloud.personalAgent.copyCode": "Copy",
    "cloud.personalAgent.signOut": "Sign out",
    "cloud.personalAgent.signingOut": "Signing out {agent} from this Cloud Computer…",
    "cloud.personalAgent.cloudAccountFallback": "Cloud VM · Independent OAuth",
    "cloud.personalAgent.cancelAuth": "Cancel",
    "cloud.personalAgent.notInstalledHint": "{agent} is not installed yet. Click below to install only {agent} on your Personal Agent VM.",
    "cloud.personalAgent.installButton": "Install {agent}",
    "cloud.personalAgent.installing": "Installing {agent} into your Personal Agent VM{elapsed}… Usually takes 15–45s.",
    "cloud.personalAgent.unavailable": "Personal BYO Agents are not enabled on this server.",
    "cloud.personalAgent.retry": "Retry",
    "cloud.personalAgent.startingVmNotice": "Personal Agent VM is starting — wait for {agent} status check before sending.",
    "cloud.personalAgent.startingVmChip": "Starting VM…",
    "cloud.personalAgent.checkingChip": "Checking…",
    "cloud.personalAgent.installRequiredNotice": "Install {agent} in the model menu before sending.",
    "cloud.personalAgent.notInstalledChip": "Not installed",
    "cloud.personalAgent.installingChip": "Installing…",
    "cloud.personalAgent.signInRequiredNotice": "Sign in to {agent} in the model menu before sending.",
    "cloud.personalAgent.signInChip": "Sign in",
    "cloud.personalAgent.authUnknownHint": "Checking {agent} sign-in status…",
    "cloud.personalAgent.authUnknownNotice": "Checking {agent} sign-in status. Wait a moment or retry.",
    "cloud.agentCompute.setup.step1": "Step 1",
    "cloud.agentCompute.setup.step2": "Step 2",
    "cloud.agentCompute.setup.installTitle": "Install {agent}",
    "cloud.agentCompute.setup.loginTitle": "Sign in to your {agent} account",
    "cloud.agentCompute.setup.installedDone": "Installed",
    "cloud.agentCompute.setup.installing": "Installing…",
    "cloud.agentCompute.setup.installFailed": "Install failed",
    "cloud.agentCompute.setup.installButton": "Install",
    "cloud.agentCompute.setup.waitingInstall": "Waiting for install",
    "cloud.agentCompute.setup.loginBrowser": "Sign in in browser",
    "cloud.agentCompute.setup.loginDevice": "Sign in with code",
    "cloud.agentCompute.setup.waitingBrowser": "Finish sign-in in your browser…",
    "cloud.agentCompute.setup.checkingAuth": "Checking {agent} sign-in status…",
    "cloud.agentCompute.setup.preparing": "Preparing cloud computer for {agent}…",
    "cloud.agentCompute.setup.composerLocked": "Finish the setup steps above to start chatting…",
    "cloud.agentCompute.error.signInCloudFirst": "Sign in to your PuppyOne account first, then try again.",
    "cloud.agentCompute.error.startingOrReconnecting": "Your cloud computer is starting up. Wait a few seconds and try again.",
    "cloud.agentCompute.error.connectionInterrupted": "Connection to your cloud computer was interrupted. Please click Retry.",
    "cloud.agentCompute.error.restarting": "Your cloud computer is restarting. Wait a few seconds and try again.",
    "cloud.agentCompute.error.runtimeUpdating": "Your cloud computer is updating its environment. Wait a moment and try again.",
    "cloud.agentCompute.error.commandFailed": "The tool ran into an error on your cloud computer. Please try again.",
    "cloud.agentCompute.error.paused": "Your cloud computer is asleep or restarting. Click Retry to wake it.",
    "cloud.agentCompute.error.accessDenied": "You do not have access to this cloud computer. Check your account and try again.",
    "cloud.agentCompute.error.temporarilyUnavailable": "Cloud computer service is temporarily unavailable. Please try again later.",
    "cloud.agentCompute.error.requestFailed": "Could not complete the request. Please try again.",
    "cloud.agentCompute.error.unexpectedResponse": "Received an unexpected reply from the server. Please try again.",
    "cloud.agentCompute.error.unknownOutcome": "Could not confirm whether the request succeeded. Please try again.",
    "cloud.agentCompute.error.billingDisabled": "Cloud billing is not enabled for this workspace. Enable billing in workspace settings to continue.",
    "cloud.agentCompute.error.projectLimitReached": "You have reached the project limit for this workspace. Upgrade your plan or remove unused projects.",
    "cloud.agentCompute.error.startFailed": "Could not start your cloud computer. Please click Retry.",
    "cloud.agentCompute.error.startTimedOut": "Starting your cloud computer took too long. Please click Retry.",
    "cloud.agentCompute.error.streamConnectFailed": "Could not connect to your cloud computer for this conversation. Please try sending again.",
    "cloud.agentCompute.error.localRuntimeFailed": "Could not start the local chat helper. Restart the app and try again.",
    "cloud.agentCompute.error.authUrlMissing": "Could not start sign-in on your cloud computer. Please try again.",
    "cloud.agentCompute.error.authModeUnsupported": "This sign-in flow requires finishing in your browser. Please retry sign-in.",
    "cloud.agentCompute.error.authTimedOut": "Browser sign-in timed out. Please try signing in again.",
    "cloud.agentCompute.error.authPortBusy": "Could not open a local sign-in callback port. Close conflicting apps and retry.",
    "cloud.agentCompute.error.authCancelled": "Sign-in was cancelled.",
    "cloud.agentCompute.error.authMalformedRedirect": "The sign-in confirmation link was incomplete. Please try signing in again.",
    "cloud.agentCompute.error.authRelayFailed": "Local sign-in handoff ran into an error. Please try signing in again.",
    "cloud.agentCompute.error.browserOpenFailed": "Could not open your browser automatically. Check your default browser settings and retry.",
    "cloud.agentCompute.error.deviceAuthFailed": "Device code sign-in did not complete. Please try again.",
    "cloud.agentCompute.error.authStillLoggedOut": "Sign-in finished, but your account is not active yet. Click Retry to check again.",
    "cloud.agentCompute.error.logoutStillSignedIn": "Sign-out finished, but the account still appears signed in. Please try signing out again.",
    "cloud.agentCompute.error.noModelsLoaded": "Could not load available models for {agent}. Click Retry to check again.",
    "cloud.personalAgent.hostedDescription": "Uses PuppyOne managed cloud credits.",
    "puppytwo.machine.thisMac": "This Mac",
    "puppytwo.machine.thisComputer": "This computer",
    "puppytwo.machine.cloudComputer": "Cloud computer",
    "puppytwo.place.noFolder": "No folder",
    "puppytwo.place.noFolderDetail": "Works in your home folder",
    "puppytwo.place.chooseFolder": "Choose folder…",
    "puppytwo.place.addFolder": "Add folder…",
    "puppytwo.place.setUp": "Set up",
    "puppytwo.place.workIn": "Work in {folder} instead",
    "puppytwo.place.showSubfolders": "Show folders inside",
    "puppytwo.place.hideSubfolders": "Hide folders inside",
    "puppytwo.place.menuLabel": "Where the Agent works",
    "puppytwo.place.folder": "Folder",
    "puppytwo.sidebar.newChat": "New chat",
    "puppytwo.sidebar.newChatHere": "New chat here",
    "puppytwo.sidebar.newSpace": "New space",
    "puppytwo.sidebar.chats": "Chats",
    "puppytwo.sidebar.moveTo": "Move to",
    "puppytwo.sidebar.moveToNewSpace": "New space…",
    "puppytwo.sidebar.moveOut": "Move out of space",
    "puppytwo.sidebar.rename": "Rename",
    "puppytwo.sidebar.delete": "Delete",
    "puppytwo.sidebar.deleteSpace": "Delete space",
    "puppytwo.sidebar.stillRunning": "Still running",
    "puppytwo.sidebar.dropHere": "Drag chats here",
    "puppytwo.sidebar.spaceChats": "{count, plural, one {# chat} other {# chats}}",
    "puppytwo.sidebar.more": "More",
    "puppytwo.sidebar.renameCard": "Rename",
    "puppytwo.sidebar.cardChats": "{count, plural, one {# chat} other {# chats}}",
    "puppytwo.computer.working": "working",
    "puppytwo.computer.openFiles": "Open files",
    "puppytwo.computer.openScreen": "Open screen",
    "puppytwo.computer.openSettings": "Computer settings",
    "puppytwo.computer.delete": "Delete computer…",
    "puppytwo.computer.deleteTitle": "Delete cloud computer",
    "puppytwo.computer.deleteDescription": "Delete \"{computer}\"? Its files, chat history, and cloud environment will be permanently removed for everyone.",
    "puppytwo.computer.deleteAction": "Delete computer",
    "puppytwo.computer.deleting": "Deleting…",
    "cloud.sandbox.screen.resolution": "Resolution",
    "cloud.sandbox.screen.resolutionDefault": "Default",
    "cloud.sandbox.screen.resolutionTall": "Tall",
    "cloud.sandbox.screen.screenshot": "Screenshot",
    "cloud.sandbox.screen.screenshotCopied": "Copied",
    "cloud.sandbox.screen.reconnect": "Reconnect",
    "cloud.sandbox.screen.displayOptions": "Display options",
    "cloud.sandbox.screen.powerSleep": "Sleep display",
    "cloud.sandbox.screen.powerWake": "Wake display",
    "cloud.sandbox.screen.displayAsleep": "Display asleep · Click to wake",
    "cloud.sandbox.screen.asleepWorking": "{name} is working in background · Click to wake",
    "puppytwo.sidebar.foldChats": "Collapse chats",
    "puppytwo.sidebar.expandChats": "Expand chats",
    "puppytwo.computer.customize": "Customize…",
    "puppytwo.computer.looksLike": "Looks like",
    "puppytwo.computer.color": "Color",
    "puppytwo.computer.bannerColor": "Banner",
    "puppytwo.computer.bannerColorHint": "Shown above the new-chat composer for this computer",
    "puppytwo.computer.bannerReroll": "Reroll",
    "puppytwo.computer.bannerColorNone": "Neutral",
    "puppytwo.computer.color.slate": "Slate",
    "puppytwo.computer.color.steel": "Steel Blue",
    "puppytwo.computer.color.violet": "Muted Violet",
    "puppytwo.computer.color.sage": "Sage Green",
    "puppytwo.computer.color.ochre": "Warm Ochre",
    "puppytwo.computer.color.rose": "Dusty Rose",
    "puppytwo.computer.color.olive": "Olive",
    "puppytwo.computer.color.teal": "Muted Teal",
    "puppytwo.computer.namePlaceholder": "Computer name",
    "puppytwo.computer.shape.macbook": "MacBook",
    "puppytwo.computer.shape.apple2": "Green screen",
    "puppytwo.computer.shape.lisa": "Lisa",
    "puppytwo.computer.shape.mac1984": "1984",
    "puppytwo.computer.shape.nextcube": "Cube",
    "puppytwo.computer.shape.imacg3": "Bondi",
    "puppytwo.computer.shape.imacg4": "Lamp",
    "puppytwo.computer.shape.macpro13": "Trash can",
    "puppytwo.computer.shape.thinkpad": "Red dot",
    "puppytwo.computer.shape.spectrum": "Rainbow",
    "puppytwo.computer.shape.cray1": "Love seat",
    "puppytwo.computer.shape.alto": "Portrait",
    "puppytwo.sidebar.search": "Search",
    "puppytwo.sidebar.noMatches": "No matches",
    "puppytwo.sidebar.empty": "Empty",
    "puppytwo.pane.splitRight": "Split right",
    "puppytwo.pane.splitDown": "Split down",
    "puppytwo.pane.close": "Close",
    "puppytwo.pane.closeTerminal": "Close terminal",
    "puppytwo.pane.dragToMove": "Drag to move",
    "puppytwo.pane.restartTerminal": "Start again",
    "puppytwo.terminal.restartHint": "Press Enter to start it again.",
    "cloud.agent.sender.you": "You",
    "cloud.agent.sender.teammate": "Teammate",
    "cloud.agent.channel.team": "Team visible",
    "cloud.agent.channel.teamShort": "Team",
    "cloud.agent.channel.private": "Only me",
    "cloud.agent.channel.teamHint": "Teammates on this computer can view and take over this task.",
    "cloud.agent.channel.activeTeammate": "{name} is working with {agent}…",
    "cloud.agent.channel.activeSomeone": "A teammate is working with {agent}…",
    "cloud.agent.channel.stopAndTakeOver": "Stop & take over",
    "cloud.agent.channel.stopAndSend": "Stop & send",
    "cloud.agent.channel.takingOver": "Taking over…",
    "cloud.agent.channel.upgradeRequired": "Update the cloud backend to enable team task sharing.",
    "cloud.agent.sidebar.channels": "Cloud tasks",
    "cloud.agent.sidebar.newTeamChat": "New chat",
    "cloud.agent.task.teamVisible": "Team visible",
    "agent.toolStep.ranCommands": "Ran {value} commands",
    "agent.chip.openInPreview": "Click to view in right sidebar",
    "agent.chip.openInBrowser": "Click to open in right sidebar browser",
    "agent.turn.workingFor": "Working for {duration}",
    "agent.timeline.whereTimeWent": "Where the time went",
    "agent.timeline.soFar": "So far",
    "agent.timeline.table": "Table",
    "agent.timeline.col.kind": "Kind",
    "agent.timeline.col.steps": "Steps",
    "agent.timeline.col.time": "Time",
    "agent.timeline.col.share": "Share",
    "agent.timeline.lane.think": "Thinking",
    "agent.timeline.lane.explore": "Explore",
    "agent.timeline.lane.run": "Run",
    "agent.timeline.lane.edit": "Edit",
    "agent.timeline.lane.waiting": "Waiting",
    "agent.timeline.lane.output": "Output",
    "agent.toolStep.commands": "{count, plural, one {{value} command} other {{value} commands}}",
    "agent.toolStep.folders": "{count, plural, one {{value} folder} other {{value} folders}}",
    "agent.toolStep.listSep": ", ",
    "agent.toolStep.failedExit": "failed · exit {code}",
    "agent.toolStep.failed": "failed",
    "agent.toolStep.showAllLines": "Show all {value} lines",
    "agent.toolStep.showLess": "Show less",
    "agent.toolStep.copyCommand": "Copy",
    "agent.message.copy": "Copy",
    "agent.message.copied": "Copied",
    "cloud.agent.task.onlyMe": "Only me",
    "cloud.agent.task.onlyYou": "Only you",
    "cloud.agent.task.statusWorking": "Working",
    "cloud.agent.task.statusWaiting": "Waiting for reply",
    "cloud.agent.task.statusDone": "Done",
    "cloud.agent.task.ownerTag": "{name}'s task",
    "cloud.agent.task.readOnlyNotice": "This is {name}'s task. You can view it, but can't send messages here.",
    "cloud.agent.task.readOnlySomeone": "This is a teammate's task. You can view it, but can't send messages here.",
    "cloud.agent.task.forkNew": "New task from this",
    "cloud.agent.task.takeOver": "Take over this task",
    "cloud.agent.task.takingOver": "Taking over…",
    "cloud.agent.task.tookOverNotice": "{name} took over this task",
    "cloud.agent.task.lockMenu": "Lock, only me",
    "cloud.agent.task.lockDetail": "This task will disappear from teammates' sidebars.",
    "cloud.agent.task.unlockMenu": "Share with team",
    "cloud.agent.task.unlockConfirmTitle": "Share \"{title}\" with the team?",
    "cloud.agent.task.unlockConfirmBody": "Once opened, team members will be able to see this task's entire prior history.",
    "cloud.agent.task.unlockConfirmAction": "Share with team",
    "cloud.agent.task.forkSeed": "Based on {name}'s task \"{title}\":\n",
    "cloud.agent.task.forkSeedAnon": "Based on task \"{title}\":\n"
  },
  "zh-Hans": {
    "puppytwo.brand.name": "PuppyOne",
    "puppytwo.view.ide": "IDE 视图",
    "puppytwo.view.ade": "ADE 视图",
    "settings.experimental.groups.view": "视图",
    "puppytwo.experimental.view.title": "工作区",
    "puppytwo.launcher.title": "今天想做什么？",
    "puppytwo.launcher.titleLocal": "想在这台电脑上开始做什么？",
    "puppytwo.launcher.titleCloud": "想在云端开始做什么？",
    "puppytwo.launcher.switchToTerminal": "切换到终端",
    "puppytwo.sidebar.new": "New",
    "puppytwo.sidebar.createNew": "Create New",
    "puppytwo.sidebar.newThread": "新对话",
    "puppytwo.sidebar.threads": "Threads",
    "puppytwo.sidebar.recent": "最近会话",
    "puppytwo.sidebar.projects": "项目",
    "puppytwo.sidebar.noThreads": "向 Agent 发送消息以开始新会话",
    "puppytwo.sidebar.noProjects": "暂无项目",
    "puppytwo.sidebar.allProjects": "全部项目",
    "puppytwo.sidebar.openFolder": "打开文件夹…",
    "puppytwo.sidebar.collapse": "收起侧边栏",
    "puppytwo.sidebar.expand": "展开侧边栏",
    "puppytwo.inspector.files": "文件",
    "puppytwo.inspector.preview": "预览",
    "puppytwo.inspector.screen": "屏幕",
    "puppytwo.inspector.changes": "变更",
    "puppytwo.inspector.history": "历史",
    "puppytwo.inspector.close": "关闭检查器",
    "puppytwo.inspector.expand": "展开右侧边栏",
    "puppytwo.inspector.collapse": "收起右侧边栏",
    "puppytwo.inspector.showFiles": "显示文件",
    "puppytwo.inspector.hideFiles": "隐藏文件",
    "puppytwo.inspector.showPreview": "显示预览",
    "puppytwo.inspector.hidePreview": "隐藏预览",
    "puppytwo.inspector.noOpenFile": "从「文件」或 Agent 消息中点击任意文件，即可在此处预览和编辑。",
    "puppytwo.inspector.browseFiles": "浏览文件",
    "puppytwo.inspector.screenEmptyTitle": "当前工作区暂无实时桌面屏幕",
    "puppytwo.inspector.screenEmptyDetail": "将项目发布到云电脑，或打开本机 Computer Mode 工作区，即可在这里与 Agent 并排查看并接管实时桌面。",
    "puppytwo.inspector.publishToCloud": "发布到云端",
    "puppytwo.inspector.cloudComputerSettings": "云电脑设置",
    "shell.navigation.projectSettings": "项目设置",
    "puppytwo.inspector.settings": "设置",
    "puppytwo.inspector.computerActions": "电脑操作",
    "puppytwo.inspector.statusRunning": "运行中",
    "puppytwo.inspector.statusThisComputer": "本机电脑",
    "puppytwo.inspector.screenReady": "就绪",
    "puppytwo.inspector.screenLocked": "需升级 / 充值",
    "puppytwo.inspector.screenNotActivated": "未激活",
    "puppytwo.inspector.screenUnavailable": "不可用",
    "puppytwo.inspector.activateScreen": "激活屏幕",
    "puppytwo.inspector.activatingScreen": "正在激活屏幕…",
    "puppytwo.inspector.unlockScreenTitle": "解锁云端屏幕",
    "puppytwo.inspector.activateScreenTitle": "激活云端屏幕",
    "puppytwo.inspector.activateScreenDetail": "激活这台云电脑的实时桌面，方便你与 Agent 并排浏览和操作。激活过程会完整保留所有项目文件。",
    "puppytwo.inspector.activateScreenPlanDetail": "这台云电脑已内置实时 Linux 桌面。升级付费方案或充值额度后，即可随时查看和操控屏幕，并让 Agent 可视化使用桌面。",
    "puppytwo.inspector.connectingScreenTitle": "正在连接这台电脑",
    "puppytwo.inspector.connectingThisComputer": "正在连接这台电脑",
    "puppytwo.inspector.connectingScreenDetail": "请稍候，云电脑就绪后即可激活或打开屏幕。",
    "puppytwo.inspector.upgradeToEnableScreen": "升级 / 充值解锁",
    "cloud.settings.computer.installing": "正在为这台云电脑激活屏幕（约 15 秒），所有项目文件都会完整保留。",
    "cloud.settings.computer.planRequired": "升级付费方案或充值额度后，即可激活云电脑实时屏幕。",
    "cloud.settings.computer.workbenchBusy": "这台云电脑当前有正在执行的 Agent 任务，请等待任务完成后再激活屏幕。",
    "cloud.catalog.projectLimitReached": "当前空间已达到云电脑数量上限，请升级套餐或删除一台现有云电脑后再新建。",
    "puppytwo.inspector.fieldName": "名称",
    "puppytwo.inspector.fieldLooksLike": "外观",
    "puppytwo.inspector.fieldStatus": "状态",
    "puppytwo.inspector.fieldWorkspace": "文件夹",
    "puppytwo.inspector.fieldFilesView": "文件视图",
    "puppytwo.picker.searchModels": "搜索模型…",
    "puppytwo.picker.reasoning": "推理强度",
    "puppytwo.picker.mode": "模式",
    "puppytwo.picker.showMore": "显示更多",
    "puppytwo.picker.loadingModels": "正在加载模型…",
    "puppytwo.picker.noMatchingModels": "未找到匹配的模型",
    "puppytwo.picker.defaultModel": "默认",
    "puppytwo.picker.noReasoning": "{model} 没有推理设置。",
    "puppytwo.picker.resetReasoning": "恢复为 {effort}",
    "puppytwo.picker.effortNone": "无",
    "puppytwo.picker.effortMinimal": "极简",
    "puppytwo.picker.effortLow": "低",
    "puppytwo.picker.effortMedium": "中",
    "puppytwo.picker.effortHigh": "高",
    "puppytwo.picker.effortXhigh": "极高",
    "puppytwo.picker.effortMax": "最高",
    "cloud.personalAgent.personalQuota": "个人订阅额度",
    "cloud.personalAgent.managedCloud": "云端托管额度",
    "cloud.personalAgent.waking": "第 1/2 步 · 正在启动云电脑（{phase}）… 启动后将检查 {agent} 是否已安装。",
    "cloud.personalAgent.wakingPhase.queueing": "排队分配中",
    "cloud.personalAgent.wakingPhase.allocating": "准备云电脑环境",
    "cloud.personalAgent.wakingPhase.mounting": "挂载工作区",
    "cloud.personalAgent.wakingPhase.verifying": "校验连接",
    "cloud.personalAgent.checking": "正在检查云电脑状态…",
    "cloud.personalAgent.discovering": "第 2/2 步 · 云电脑已就绪，正在检查 {agent} 是否已安装…",
    "cloud.personalAgent.signInHint": "为这台云电脑单独登录你的 {agent} 账号（与本机登录互不影响）。",
    "cloud.personalAgent.expiredHint": "这台云电脑上的 {agent} 登录已过期或失效，请重新登录。",
    "cloud.personalAgent.signInButton": "在浏览器中登录",
    "cloud.personalAgent.signInDeviceButton": "使用设备码登录",
    "cloud.personalAgent.signInBrowserFallbackButton": "浏览器登录",
    "cloud.personalAgent.waitingAuth": "请在浏览器中完成登录，登录信息仅保存在这台云电脑内。",
    "cloud.personalAgent.waitingDeviceCode": "请在浏览器验证页输入下方一次性设备码，确认授权给这台云电脑：",
    "cloud.personalAgent.openVerifyPage": "打开授权验证页",
    "cloud.personalAgent.copyCode": "复制",
    "cloud.personalAgent.signOut": "退出登录",
    "cloud.personalAgent.signingOut": "正在从这台云电脑退出 {agent}…",
    "cloud.personalAgent.cloudAccountFallback": "云电脑 · 独立账号",
    "cloud.personalAgent.cancelAuth": "取消",
    "cloud.personalAgent.notInstalledHint": "{agent} 尚未安装，点击下方按钮安装到你的云电脑。",
    "cloud.personalAgent.installButton": "安装 {agent}",
    "cloud.personalAgent.installing": "正在安装 {agent} 到你的云电脑{elapsed}… 首次安装约需 15–45 秒。",
    "cloud.personalAgent.unavailable": "当前服务器暂未开启云端自备 Agent。",
    "cloud.personalAgent.retry": "重试",
    "cloud.personalAgent.startingVmNotice": "云电脑正在启动并检查 {agent} 状态，请稍候再发送。",
    "cloud.personalAgent.startingVmChip": "启动中…",
    "cloud.personalAgent.checkingChip": "检查中…",
    "cloud.personalAgent.installRequiredNotice": "发送前请先完成 {agent} 安装。",
    "cloud.personalAgent.notInstalledChip": "未安装",
    "cloud.personalAgent.installingChip": "安装中…",
    "cloud.personalAgent.signInRequiredNotice": "发送前请先登录 {agent}。",
    "cloud.personalAgent.signInChip": "需登录",
    "cloud.personalAgent.authUnknownHint": "正在检查 {agent} 登录状态…",
    "cloud.personalAgent.authUnknownNotice": "正在检查 {agent} 登录状态，请稍候或重试。",
    "cloud.agentCompute.setup.step1": "第 1 步",
    "cloud.agentCompute.setup.step2": "第 2 步",
    "cloud.agentCompute.setup.installTitle": "安装 {agent}",
    "cloud.agentCompute.setup.loginTitle": "登录你的 {agent} 账号",
    "cloud.agentCompute.setup.installedDone": "已安装",
    "cloud.agentCompute.setup.installing": "安装中…",
    "cloud.agentCompute.setup.installFailed": "安装失败",
    "cloud.agentCompute.setup.installButton": "安装",
    "cloud.agentCompute.setup.waitingInstall": "等待安装完成",
    "cloud.agentCompute.setup.loginBrowser": "去浏览器登录",
    "cloud.agentCompute.setup.loginDevice": "使用设备码登录",
    "cloud.agentCompute.setup.waitingBrowser": "请在浏览器中完成登录…",
    "cloud.agentCompute.setup.checkingAuth": "正在检查 {agent} 登录状态…",
    "cloud.agentCompute.setup.preparing": "正在准备云电脑，马上检查 {agent}…",
    "cloud.agentCompute.setup.composerLocked": "完成上方准备步骤后即可开始对话…",
    "cloud.agentCompute.error.signInCloudFirst": "请先登录 PuppyOne 账号后再试。",
    "cloud.agentCompute.error.startingOrReconnecting": "云电脑正在启动或重新连接，请稍等几秒后再试。",
    "cloud.agentCompute.error.connectionInterrupted": "与云电脑的连接中断了，请点击重试。",
    "cloud.agentCompute.error.restarting": "云电脑正在重启，稍等几秒再试。",
    "cloud.agentCompute.error.runtimeUpdating": "云电脑正在更新环境，请稍等片刻后再试。",
    "cloud.agentCompute.error.commandFailed": "云电脑执行操作失败，请点击重试。",
    "cloud.agentCompute.error.paused": "云电脑处于休眠或重启中，请点击重试来唤醒。",
    "cloud.agentCompute.error.accessDenied": "没有权限访问这台云电脑，请确认当前账号后重试。",
    "cloud.agentCompute.error.temporarilyUnavailable": "云电脑服务暂时不可用，请稍后再试。",
    "cloud.agentCompute.error.requestFailed": "请求未能完成，请稍后重试。",
    "cloud.agentCompute.error.unexpectedResponse": "服务返回异常，请稍后重试。",
    "cloud.agentCompute.error.unknownOutcome": "暂时无法确认操作结果，请稍后重试。",
    "cloud.agentCompute.error.billingDisabled": "当前工作区未开启云端计费，请在工作区设置中开启后再试。",
    "cloud.agentCompute.error.projectLimitReached": "当前工作区项目数量已达上限，请升级套餐或清理闲置项目后再试。",
    "cloud.agentCompute.error.startFailed": "云电脑启动失败，请点击重试。",
    "cloud.agentCompute.error.startTimedOut": "云电脑启动超时，请点击重试。",
    "cloud.agentCompute.error.streamConnectFailed": "暂时无法连接到云电脑，请重新发送试试。",
    "cloud.agentCompute.error.localRuntimeFailed": "本地对话组件启动失败，请重启应用后再试。",
    "cloud.agentCompute.error.authUrlMissing": "未能获取登录链接，请点击重试。",
    "cloud.agentCompute.error.authModeUnsupported": "需要在浏览器中完成登录验证，请重试登录。",
    "cloud.agentCompute.error.authTimedOut": "浏览器登录超时，请重新点击登录。",
    "cloud.agentCompute.error.authPortBusy": "本机登录回调端口被占用，请关闭冲突程序后重试。",
    "cloud.agentCompute.error.authCancelled": "已取消登录。",
    "cloud.agentCompute.error.authMalformedRedirect": "登录回调信息不完整，请重新登录。",
    "cloud.agentCompute.error.authRelayFailed": "本机登录中转出错，请重新尝试登录。",
    "cloud.agentCompute.error.browserOpenFailed": "无法自动打开浏览器，请检查系统默认浏览器设置后重试。",
    "cloud.agentCompute.error.deviceAuthFailed": "设备码登录未完成，请重新获取设备码再试。",
    "cloud.agentCompute.error.authStillLoggedOut": "登录流程已结束，但尚未检测到账号生效，请点击重试或重新登录。",
    "cloud.agentCompute.error.logoutStillSignedIn": "退出流程已结束，但账号仍显示为已登录，请重试退出。",
    "cloud.agentCompute.error.noModelsLoaded": "未能获取到 {agent} 的可用模型，请点击重试。",
    "cloud.personalAgent.hostedDescription": "使用 PuppyOne 云端托管额度。",
    "puppytwo.machine.thisMac": "这台 Mac",
    "puppytwo.machine.thisComputer": "这台电脑",
    "puppytwo.machine.cloudComputer": "云电脑",
    "puppytwo.place.noFolder": "不选文件夹",
    "puppytwo.place.noFolderDetail": "在你的主目录里干活",
    "puppytwo.place.chooseFolder": "选择文件夹…",
    "puppytwo.place.addFolder": "添加文件夹…",
    "puppytwo.place.setUp": "去设置",
    "puppytwo.place.workIn": "改在 {folder} 中工作",
    "puppytwo.place.showSubfolders": "展开子文件夹",
    "puppytwo.place.hideSubfolders": "收起子文件夹",
    "puppytwo.place.menuLabel": "选择工作位置",
    "puppytwo.place.folder": "文件夹",
    "puppytwo.sidebar.newChat": "新对话",
    "puppytwo.sidebar.newChatHere": "在这里新建对话",
    "puppytwo.sidebar.newSpace": "新建 Space",
    "puppytwo.sidebar.chats": "对话",
    "puppytwo.sidebar.moveTo": "放进",
    "puppytwo.sidebar.moveToNewSpace": "新建 Space…",
    "puppytwo.sidebar.moveOut": "移出 Space",
    "puppytwo.sidebar.rename": "重命名",
    "puppytwo.sidebar.delete": "删除",
    "puppytwo.sidebar.deleteSpace": "删除 Space",
    "puppytwo.sidebar.stillRunning": "还在运行",
    "puppytwo.sidebar.dropHere": "把对话拖到这里",
    "puppytwo.sidebar.spaceChats": "{count} 个对话",
    "puppytwo.sidebar.more": "更多",
    "puppytwo.sidebar.renameCard": "重命名",
    "puppytwo.sidebar.cardChats": "{count} 个对话",
    "puppytwo.computer.working": "工作中",
    "puppytwo.computer.openFiles": "查看文件",
    "puppytwo.computer.openScreen": "打开屏幕",
    "puppytwo.computer.openSettings": "电脑设置",
    "puppytwo.computer.delete": "删除电脑…",
    "puppytwo.computer.deleteTitle": "删除云电脑",
    "puppytwo.computer.deleteDescription": "确定删除“{computer}”？它的文件、对话记录和云端环境将对所有成员永久移除。",
    "puppytwo.computer.deleteAction": "删除电脑",
    "puppytwo.computer.deleting": "正在删除…",
    "cloud.sandbox.screen.resolution": "分辨率",
    "cloud.sandbox.screen.resolutionDefault": "默认",
    "cloud.sandbox.screen.resolutionTall": "竖屏",
    "cloud.sandbox.screen.screenshot": "截图",
    "cloud.sandbox.screen.screenshotCopied": "已复制",
    "cloud.sandbox.screen.reconnect": "重新连接",
    "cloud.sandbox.screen.displayOptions": "显示设置",
    "cloud.sandbox.screen.powerSleep": "息屏（后台继续运行）",
    "cloud.sandbox.screen.powerWake": "亮屏",
    "cloud.sandbox.screen.displayAsleep": "屏幕已息屏 · 点击亮屏",
    "cloud.sandbox.screen.asleepWorking": "{name} 正在后台运行 · 点击亮屏查看",
    "puppytwo.sidebar.foldChats": "收起对话",
    "puppytwo.sidebar.expandChats": "展开对话",
    "puppytwo.computer.customize": "改名字和样子…",
    "puppytwo.computer.looksLike": "外形",
    "puppytwo.computer.color": "颜色",
    "puppytwo.computer.bannerColor": "输入框横幅",
    "puppytwo.computer.bannerColorHint": "仅用于这台电脑的新对话输入框顶部",
    "puppytwo.computer.bannerReroll": "换一身",
    "puppytwo.computer.bannerColorNone": "默认灰",
    "puppytwo.computer.color.slate": "石板灰",
    "puppytwo.computer.color.steel": "钢青蓝",
    "puppytwo.computer.color.violet": "雾紫",
    "puppytwo.computer.color.sage": "鼠尾草绿",
    "puppytwo.computer.color.ochre": "暖赭",
    "puppytwo.computer.color.rose": "干枯玫瑰",
    "puppytwo.computer.color.olive": "橄榄绿",
    "puppytwo.computer.color.teal": "青碧",
    "puppytwo.computer.namePlaceholder": "电脑名称",
    "puppytwo.computer.shape.macbook": "MacBook",
    "puppytwo.computer.shape.apple2": "绿屏 Apple II",
    "puppytwo.computer.shape.lisa": "Lisa",
    "puppytwo.computer.shape.mac1984": "1984",
    "puppytwo.computer.shape.nextcube": "Cube",
    "puppytwo.computer.shape.imacg3": "Bondi",
    "puppytwo.computer.shape.imacg4": "台灯 iMac",
    "puppytwo.computer.shape.macpro13": "垃圾桶",
    "puppytwo.computer.shape.thinkpad": "小红点",
    "puppytwo.computer.shape.spectrum": "彩虹机",
    "puppytwo.computer.shape.cray1": "Cray-1",
    "puppytwo.computer.shape.alto": "竖屏 Alto",
    "puppytwo.sidebar.search": "搜索",
    "puppytwo.sidebar.noMatches": "没有找到",
    "puppytwo.sidebar.empty": "空",
    "puppytwo.pane.splitRight": "左右分屏",
    "puppytwo.pane.splitDown": "上下分屏",
    "puppytwo.pane.close": "关闭",
    "puppytwo.pane.closeTerminal": "关闭终端",
    "puppytwo.pane.dragToMove": "拖动来移动",
    "puppytwo.pane.restartTerminal": "重新开始",
    "puppytwo.terminal.restartHint": "按回车重新开始。",
    "cloud.agent.sender.you": "你",
    "cloud.agent.sender.teammate": "同事",
    "cloud.agent.channel.team": "团队可见",
    "cloud.agent.channel.teamShort": "团队",
    "cloud.agent.channel.private": "只有我",
    "cloud.agent.channel.teamHint": "这台团队云电脑里的成员可以看到这个任务，也可以接手。",
    "cloud.agent.channel.activeTeammate": "{name} 正在与 {agent} 处理任务…",
    "cloud.agent.channel.activeSomeone": "同事正在与 {agent} 处理任务…",
    "cloud.agent.channel.stopAndTakeOver": "停止并接手",
    "cloud.agent.channel.stopAndSend": "停止并发送",
    "cloud.agent.channel.takingOver": "正在接手…",
    "cloud.agent.channel.upgradeRequired": "请先更新云端后端服务以启用团队任务共享。",
    "cloud.agent.sidebar.channels": "云端任务",
    "cloud.agent.sidebar.newTeamChat": "新建对话",
    "cloud.agent.task.teamVisible": "团队可见",
    "agent.toolStep.ranCommands": "运行了 {value} 条命令",
    "agent.chip.openInPreview": "点击在右侧栏预览查看",
    "agent.chip.openInBrowser": "点击在右侧栏浏览器中打开",
    "agent.turn.workingFor": "正在处理 {duration}",
    "agent.timeline.whereTimeWent": "时间分配",
    "agent.timeline.soFar": "截至目前",
    "agent.timeline.table": "表格",
    "agent.timeline.col.kind": "分类",
    "agent.timeline.col.steps": "步数",
    "agent.timeline.col.time": "耗时",
    "agent.timeline.col.share": "占比",
    "agent.timeline.lane.think": "思考",
    "agent.timeline.lane.explore": "查阅",
    "agent.timeline.lane.run": "命令",
    "agent.timeline.lane.edit": "编辑",
    "agent.timeline.lane.waiting": "等待",
    "agent.timeline.lane.output": "输出",
    "agent.toolStep.commands": "{count, plural, other {{value} 条命令}}",
    "agent.toolStep.folders": "{count, plural, other {{value} 个文件夹}}",
    "agent.toolStep.listSep": "、",
    "agent.toolStep.failedExit": "失败 · 退出码 {code}",
    "agent.toolStep.failed": "失败",
    "agent.toolStep.showAllLines": "显示全部 {value} 行",
    "agent.toolStep.showLess": "收起",
    "agent.toolStep.copyCommand": "复制",
    "agent.message.copy": "复制",
    "agent.message.copied": "已复制",
    "cloud.agent.task.onlyMe": "只有我",
    "cloud.agent.task.onlyYou": "只有你",
    "cloud.agent.task.statusWorking": "在做",
    "cloud.agent.task.statusWaiting": "等人回答",
    "cloud.agent.task.statusDone": "做完了",
    "cloud.agent.task.ownerTag": "{name} 的任务",
    "cloud.agent.task.readOnlyNotice": "这是 {name} 的任务，你可以看，不能在里面发消息。",
    "cloud.agent.task.readOnlySomeone": "这是同事的任务，你可以看，不能在里面发消息。",
    "cloud.agent.task.forkNew": "基于它开新任务",
    "cloud.agent.task.takeOver": "接手这个任务",
    "cloud.agent.task.takingOver": "正在接手…",
    "cloud.agent.task.tookOverNotice": "{name} 接手了这个任务",
    "cloud.agent.task.lockMenu": "锁上，只有我能看",
    "cloud.agent.task.lockDetail": "团队成员的侧边栏里这个任务会消失。",
    "cloud.agent.task.unlockMenu": "让团队看到",
    "cloud.agent.task.unlockConfirmTitle": "让团队看到「{title}」？",
    "cloud.agent.task.unlockConfirmBody": "打开以后，团队成员都能看到这个任务之前的全部过程。",
    "cloud.agent.task.unlockConfirmAction": "让团队看到",
    "cloud.agent.task.forkSeed": "基于 {name} 的任务「{title}」继续：\n",
    "cloud.agent.task.forkSeedAnon": "基于任务「{title}」继续：\n"
  }
}"#;

/// Localized Cloud authentication errors, including platform-specific guidance
/// when OS secure credential storage is unavailable or locked (#121).
const CLOUD_AUTH_ERROR_MESSAGES: &str = r#"{
  "en": {
    "native.auth.error.secureStorageMac": "Secure credential storage is unavailable on this Mac. Open Keychain Access to unlock your login keychain and allow PuppyOne access, then try signing in again.",
    "native.auth.error.secureStorageWindows": "Secure credential storage is unavailable on Windows. Make sure Windows Credential Manager is enabled for your user account, restart PuppyOne, and try signing in again.",
    "native.auth.error.secureStorageLinux": "Secure credential storage is unavailable on Linux. Install or unlock a desktop keyring service (such as GNOME Keyring or KWallet), restart PuppyOne, and try signing in again.",
    "native.auth.error.secureStorageGeneric": "Secure credential storage is unavailable on this device. Unlock or enable your system credential store, then try signing in again.",
    "native.auth.error.secureStorageSignOut": "Secure credential storage failed. A saved sign-in may remain; unlock your system credential store and retry sign-out before leaving this device.",
    "native.auth.error.configuration": "Cloud endpoints are missing or invalid in this build.",
    "native.auth.error.unavailable": "Cloud authentication is temporarily unavailable. Your saved sign-in has not been discarded.",
    "native.auth.error.timeout": "The Cloud request timed out. Check your connection and try again.",
    "native.auth.error.invalidResponse": "The sign-in response could not be verified. Start sign-in again from the app.",
    "native.auth.error.invalidCredentials": "Sign-in credentials expired or were revoked. Sign in again.",
    "native.auth.error.sessionChanged": "The account or service changed; this operation is no longer authorized.",
    "native.auth.error.cancelled": "Sign-in was cancelled.",
    "native.auth.error.expired": "Sign-in expired. Start again from the application.",
    "native.auth.error.noProviders": "No sign-in method is enabled for this service.",
    "native.auth.error.remoteLogoutUnavailable": "Signed out on this device. Remote session revocation could not be confirmed.",
    "native.auth.error.requestFailed": "The Cloud service could not complete this request.",
    "native.auth.error.outcomeUnknown": "The operation may have completed. Verify its outcome before trying again."
  },
  "zh-Hans": {
    "native.auth.error.secureStorageMac": "此 Mac 上的安全凭据存储不可用。请打开“钥匙串访问”解锁“登录”钥匙串并允许 PuppyOne 访问，然后再重新登录。",
    "native.auth.error.secureStorageWindows": "Windows 上的安全凭据存储不可用。请检查当前用户账户的“Windows 凭据管理器”是否正常启用，重启 PuppyOne 后再重新登录。",
    "native.auth.error.secureStorageLinux": "Linux 上的安全凭据存储不可用。请安装并解锁桌面密钥环服务（如 GNOME Keyring 或 KWallet），重启 PuppyOne 后再重新登录。",
    "native.auth.error.secureStorageGeneric": "此设备上的安全凭据存储不可用。请先解锁或启用系统的凭据存储，然后再重新登录。",
    "native.auth.error.secureStorageSignOut": "安全凭据存储失败，此设备上可能仍留有已保存的登录状态；离开设备前请先解锁系统凭据存储并重试退出登录。",
    "native.auth.error.configuration": "当前版本的 Cloud 服务地址缺失或无效。",
    "native.auth.error.unavailable": "Cloud 身份验证暂时不可用，已保存的登录状态不会被清除。",
    "native.auth.error.timeout": "Cloud 请求超时，请检查网络后重试。",
    "native.auth.error.invalidResponse": "无法验证登录响应，请从应用重新发起登录。",
    "native.auth.error.invalidCredentials": "登录凭据已过期或失效，请重新登录。",
    "native.auth.error.sessionChanged": "账号或服务已切换，当前操作不再有效。",
    "native.auth.error.cancelled": "登录已取消。",
    "native.auth.error.expired": "登录已过期，请从应用重新发起。",
    "native.auth.error.noProviders": "此服务尚未启用任何登录方式。",
    "native.auth.error.remoteLogoutUnavailable": "已在此设备上退出登录，但暂未确认远端会话注销。",
    "native.auth.error.requestFailed": "Cloud 服务无法完成此请求。",
    "native.auth.error.outcomeUnknown": "操作可能已完成，请先确认结果后再重试。"
  },
  "es": {
    "native.auth.error.secureStorageMac": "El almacenamiento seguro de credenciales no está disponible en este Mac. Abre Acceso a Llaveros para desbloquear tu llavero de inicio de sesión y permitir el acceso a PuppyOne, luego vuelve a iniciar sesión.",
    "native.auth.error.secureStorageWindows": "El almacenamiento seguro de credenciales no está disponible en Windows. Comprueba que el Administrador de credenciales de Windows esté habilitado para tu cuenta, reinicia PuppyOne y vuelve a iniciar sesión.",
    "native.auth.error.secureStorageLinux": "El almacenamiento seguro de credenciales no está disponible en Linux. Instala o desbloquea un servicio de llavero de escritorio (como GNOME Keyring o KWallet), reinicia PuppyOne y vuelve a iniciar sesión.",
    "native.auth.error.secureStorageGeneric": "El almacenamiento seguro de credenciales no está disponible en este dispositivo. Desbloquea o activa el almacén de credenciales del sistema y vuelve a iniciar sesión.",
    "native.auth.error.secureStorageSignOut": "Falló el almacenamiento seguro de credenciales. Puede quedar una sesión guardada; desbloquea el almacén de credenciales del sistema y reintenta cerrar sesión antes de dejar este dispositivo.",
    "native.auth.error.configuration": "Los puntos de conexión de Cloud faltan o no son válidos en esta compilación.",
    "native.auth.error.unavailable": "La autenticación de Cloud no está disponible temporalmente. Tu sesión guardada no se ha descartado.",
    "native.auth.error.timeout": "La solicitud a Cloud superó el tiempo de espera. Comprueba tu conexión e inténtalo de nuevo.",
    "native.auth.error.invalidResponse": "No se pudo verificar la respuesta de inicio de sesión. Inicia sesión de nuevo desde la aplicación.",
    "native.auth.error.invalidCredentials": "Las credenciales caducaron o fueron revocadas. Inicia sesión de nuevo.",
    "native.auth.error.sessionChanged": "Cambió la cuenta o el servicio; esta operación ya no está autorizada.",
    "native.auth.error.cancelled": "Se canceló el inicio de sesión.",
    "native.auth.error.expired": "El inicio de sesión caducó. Empieza de nuevo desde la aplicación.",
    "native.auth.error.noProviders": "No hay ningún método de inicio de sesión habilitado para este servicio.",
    "native.auth.error.remoteLogoutUnavailable": "Sesión cerrada en este dispositivo. No se pudo confirmar la revocación remota.",
    "native.auth.error.requestFailed": "El servicio de Cloud no pudo completar esta solicitud.",
    "native.auth.error.outcomeUnknown": "Es posible que la operación se haya completado. Verifica el resultado antes de reintentar."
  },
  "pt-BR": {
    "native.auth.error.secureStorageMac": "O armazenamento seguro de credenciais não está disponível neste Mac. Abra o Acesso às Chaves para desbloquear suas chaves de início de sessão e permitir o acesso do PuppyOne, depois tente entrar novamente.",
    "native.auth.error.secureStorageWindows": "O armazenamento seguro de credenciais não está disponível no Windows. Verifique se o Gerenciador de Credenciais do Windows está ativado para sua conta, reinicie o PuppyOne e tente entrar novamente.",
    "native.auth.error.secureStorageLinux": "O armazenamento seguro de credenciais não está disponível no Linux. Instale ou desbloqueie um serviço de chaveiro de desktop (como GNOME Keyring ou KWallet), reinicie o PuppyOne e tente entrar novamente.",
    "native.auth.error.secureStorageGeneric": "O armazenamento seguro de credenciais não está disponível neste dispositivo. Desbloqueie ou ative o armazenamento de credenciais do sistema e tente entrar novamente.",
    "native.auth.error.secureStorageSignOut": "Falha no armazenamento seguro de credenciais. Um login salvo pode permanecer; desbloqueie o armazenamento do sistema e tente sair novamente antes de deixar este dispositivo.",
    "native.auth.error.configuration": "Os endpoints do Cloud estão ausentes ou inválidos nesta compilação.",
    "native.auth.error.unavailable": "A autenticação do Cloud está temporariamente indisponível. Seu login salvo não foi descartado.",
    "native.auth.error.timeout": "A solicitação ao Cloud expirou. Verifique sua conexão e tente novamente.",
    "native.auth.error.invalidResponse": "Não foi possível verificar a resposta de login. Inicie o login novamente pelo aplicativo.",
    "native.auth.error.invalidCredentials": "As credenciais expiraram ou foram revogadas. Faça login novamente.",
    "native.auth.error.sessionChanged": "A conta ou o serviço mudou; esta operação não está mais autorizada.",
    "native.auth.error.cancelled": "O login foi cancelado.",
    "native.auth.error.expired": "O login expirou. Comece novamente pelo aplicativo.",
    "native.auth.error.noProviders": "Nenhum método de login está ativado para este serviço.",
    "native.auth.error.remoteLogoutUnavailable": "Sessão encerrada neste dispositivo. Não foi possível confirmar a revogação remota.",
    "native.auth.error.requestFailed": "O serviço Cloud não conseguiu concluir esta solicitação.",
    "native.auth.error.outcomeUnknown": "A operação pode ter sido concluída. Verifique o resultado antes de tentar novamente."
  },
  "fr": {
    "native.auth.error.secureStorageMac": "Le stockage sécurisé des identifiants n’est pas disponible sur ce Mac. Ouvrez Trousseau d’accès pour déverrouiller votre trousseau de session et autoriser PuppyOne, puis réessayez de vous connecter.",
    "native.auth.error.secureStorageWindows": "Le stockage sécurisé des identifiants n’est pas disponible sous Windows. Vérifiez que le Gestionnaire d’informations d’identification Windows est activé pour votre compte, redémarrez PuppyOne, puis réessayez de vous connecter.",
    "native.auth.error.secureStorageLinux": "Le stockage sécurisé des identifiants n’est pas disponible sous Linux. Installez ou déverrouillez un service de trousseau de bureau (comme GNOME Keyring ou KWallet), redémarrez PuppyOne, puis réessayez de vous connecter.",
    "native.auth.error.secureStorageGeneric": "Le stockage sécurisé des identifiants n’est pas disponible sur cet appareil. Déverrouillez ou activez le trousseau du système, puis réessayez de vous connecter.",
    "native.auth.error.secureStorageSignOut": "Échec du stockage sécurisé des identifiants. Une session enregistrée peut subsister ; déverrouillez le trousseau du système et réessayez de vous déconnecter avant de quitter cet appareil.",
    "native.auth.error.configuration": "Les points de terminaison Cloud sont manquants ou invalides dans cette version.",
    "native.auth.error.unavailable": "L’authentification Cloud est temporairement indisponible. Votre connexion enregistrée a été conservée.",
    "native.auth.error.timeout": "La requête Cloud a expiré. Vérifiez votre connexion et réessayez.",
    "native.auth.error.invalidResponse": "Impossible de vérifier la réponse de connexion. Recommencez depuis l’application.",
    "native.auth.error.invalidCredentials": "Les identifiants ont expiré ou été révoqués. Reconnectez-vous.",
    "native.auth.error.sessionChanged": "Le compte ou le service a changé ; cette opération n’est plus autorisée.",
    "native.auth.error.cancelled": "La connexion a été annulée.",
    "native.auth.error.expired": "La connexion a expiré. Recommencez depuis l’application.",
    "native.auth.error.noProviders": "Aucune méthode de connexion n’est activée pour ce service.",
    "native.auth.error.remoteLogoutUnavailable": "Déconnecté sur cet appareil. La révocation distante n’a pas pu être confirmée.",
    "native.auth.error.requestFailed": "Le service Cloud n’a pas pu terminer cette requête.",
    "native.auth.error.outcomeUnknown": "L’opération a peut-être abouti. Vérifiez le résultat avant de réessayer."
  },
  "de": {
    "native.auth.error.secureStorageMac": "Der sichere Anmeldedatenspeicher ist auf diesem Mac nicht verfügbar. Öffne die Schlüsselbundverwaltung, entsperre deinen Anmelde-Schlüsselbund, erlaube PuppyOne den Zugriff und versuche es erneut.",
    "native.auth.error.secureStorageWindows": "Der sichere Anmeldedatenspeicher ist unter Windows nicht verfügbar. Prüfe, ob die Windows-Anmeldeinformationsverwaltung für dein Benutzerkonto aktiviert ist, starte PuppyOne neu und versuche es erneut.",
    "native.auth.error.secureStorageLinux": "Der sichere Anmeldedatenspeicher ist unter Linux nicht verfügbar. Installiere oder entsperre einen Desktop-Schlüsselbunddienst (z. B. GNOME Keyring oder KWallet), starte PuppyOne neu und versuche es erneut.",
    "native.auth.error.secureStorageGeneric": "Der sichere Anmeldedatenspeicher ist auf diesem Gerät nicht verfügbar. Entsperre oder aktiviere den Anmeldedatenspeicher deines Systems und versuche es erneut.",
    "native.auth.error.secureStorageSignOut": "Fehler beim sicheren Anmeldedatenspeicher. Eine gespeicherte Anmeldung kann verbleiben; entsperre den Systemspeicher und versuche die Abmeldung erneut, bevor du dieses Gerät verlässt.",
    "native.auth.error.configuration": "Cloud-Endpunkte fehlen oder sind in diesem Build ungültig.",
    "native.auth.error.unavailable": "Die Cloud-Authentifizierung ist vorübergehend nicht verfügbar. Deine gespeicherte Anmeldung wurde nicht verworfen.",
    "native.auth.error.timeout": "Zeitüberschreitung bei der Cloud-Anfrage. Prüfe deine Verbindung und versuche es erneut.",
    "native.auth.error.invalidResponse": "Die Anmeldeantwort konnte nicht verifiziert werden. Starte die Anmeldung erneut in der App.",
    "native.auth.error.invalidCredentials": "Anmeldedaten sind abgelaufen oder wurden widerrufen. Bitte erneut anmelden.",
    "native.auth.error.sessionChanged": "Konto oder Dienst hat sich geändert; dieser Vorgang ist nicht mehr autorisiert.",
    "native.auth.error.cancelled": "Die Anmeldung wurde abgebrochen.",
    "native.auth.error.expired": "Die Anmeldung ist abgelaufen. Starte sie erneut in der App.",
    "native.auth.error.noProviders": "Für diesen Dienst ist keine Anmeldemethode aktiviert.",
    "native.auth.error.remoteLogoutUnavailable": "Auf diesem Gerät abgemeldet. Der Widerruf der Remote-Sitzung konnte nicht bestätigt werden.",
    "native.auth.error.requestFailed": "Der Cloud-Dienst konnte diese Anfrage nicht abschließen.",
    "native.auth.error.outcomeUnknown": "Der Vorgang wurde möglicherweise abgeschlossen. Prüfe das Ergebnis vor einem erneuten Versuch."
  },
  "ja": {
    "native.auth.error.secureStorageMac": "この Mac では安全な資格情報ストレージを利用できません。キーチェーンアクセスを開いてログインキーチェーンのロックを解除し、PuppyOne のアクセスを許可してからもう一度サインインしてください。",
    "native.auth.error.secureStorageWindows": "Windows では安全な資格情報ストレージを利用できません。お使いのアカウントで Windows 資格情報マネージャーが有効になっているか確認し、PuppyOne を再起動してからもう一度サインインしてください。",
    "native.auth.error.secureStorageLinux": "Linux では安全な資格情報ストレージを利用できません。GNOME Keyring や KWallet などのデスクトップキーリングサービスをインストールまたはロック解除し、PuppyOne を再起動してからもう一度サインインしてください。",
    "native.auth.error.secureStorageGeneric": "このデバイスでは安全な資格情報ストレージを利用できません。システムの資格情報ストレージを有効またはロック解除してから、もう一度サインインしてください。",
    "native.auth.error.secureStorageSignOut": "安全な資格情報ストレージでエラーが発生しました。保存済みのサインインが残っている可能性があります。このデバイスを離れる前にシステムの資格情報ストレージをロック解除してサインアウトを再試行してください。",
    "native.auth.error.configuration": "このビルドの Cloud エンドポイントが不足しているか無効です。",
    "native.auth.error.unavailable": "Cloud 認証は一時的に利用できません。保存済みのサインインは破棄されていません。",
    "native.auth.error.timeout": "Cloud へのリクエストがタイムアウトしました。接続を確認して再試行してください。",
    "native.auth.error.invalidResponse": "認証レスポンスを確認できませんでした。アプリからサインインをやり直してください。",
    "native.auth.error.invalidCredentials": "サインイン資格情報の有効期限が切れたか取り消されました。もう一度サインインしてください。",
    "native.auth.error.sessionChanged": "アカウントまたはサービスが変更されたため、この操作は許可されていません。",
    "native.auth.error.cancelled": "サインインがキャンセルされました。",
    "native.auth.error.expired": "サインインの有効期限が切れました。アプリからもう一度開始してください。",
    "native.auth.error.noProviders": "このサービスではサインイン方法が有効になっていません。",
    "native.auth.error.remoteLogoutUnavailable": "このデバイスからサインアウトしました。リモートセッションの取り消しは確認できませんでした。",
    "native.auth.error.requestFailed": "Cloud サービスはこのリクエストを完了できませんでした。",
    "native.auth.error.outcomeUnknown": "操作は完了している可能性があります。結果を確認してから再試行してください。"
  },
  "ko": {
    "native.auth.error.secureStorageMac": "이 Mac에서는 안전한 자격 증명 저장소를 사용할 수 없습니다. 키체인 접근을 열어 로그인 키체인의 잠금을 해제하고 PuppyOne의 접근을 허용한 다음 다시 로그인하세요.",
    "native.auth.error.secureStorageWindows": "Windows에서는 안전한 자격 증명 저장소를 사용할 수 없습니다. 사용자 계정에서 Windows 자격 증명 관리자가 활성화되어 있는지 확인하고 PuppyOne을 다시 시작한 뒤 로그인하세요.",
    "native.auth.error.secureStorageLinux": "Linux에서는 안전한 자격 증명 저장소를 사용할 수 없습니다. GNOME Keyring 또는 KWallet 같은 데스크톱 키링 서비스를 설치하거나 잠금 해제한 다음 PuppyOne을 다시 시작해 로그인하세요.",
    "native.auth.error.secureStorageGeneric": "이 기기에서는 안전한 자격 증명 저장소를 사용할 수 없습니다. 시스템 자격 증명 저장소를 잠금 해제하거나 활성화한 다음 다시 로그인하세요.",
    "native.auth.error.secureStorageSignOut": "안전한 자격 증명 저장소 오류가 발생했습니다. 저장된 로그인이 남아 있을 수 있으니 기기를 떠나기 전에 시스템 자격 증명 저장소의 잠금을 해제하고 로그아웃을 다시 시도하세요.",
    "native.auth.error.configuration": "이 빌드의 Cloud 엔드포인트가 누락되었거나 잘못되었습니다.",
    "native.auth.error.unavailable": "Cloud 인증을 일시적으로 사용할 수 없습니다. 저장된 로그인 정보는 삭제되지 않았습니다.",
    "native.auth.error.timeout": "Cloud 요청 시간이 초과되었습니다. 연결을 확인하고 다시 시도하세요.",
    "native.auth.error.invalidResponse": "로그인 응답을 확인할 수 없습니다. 앱에서 로그인을 다시 시작하세요.",
    "native.auth.error.invalidCredentials": "로그인 자격 증명이 만료되었거나 취소되었습니다. 다시 로그인하세요.",
    "native.auth.error.sessionChanged": "계정 또는 서비스가 변경되어 이 작업을 계속할 수 없습니다.",
    "native.auth.error.cancelled": "로그인이 취소되었습니다.",
    "native.auth.error.expired": "로그인 시간이 만료되었습니다. 앱에서 다시 시작하세요.",
    "native.auth.error.noProviders": "이 서비스에 활성화된 로그인 방법이 없습니다.",
    "native.auth.error.remoteLogoutUnavailable": "이 기기에서 로그아웃되었습니다. 원격 세션 해제는 확인하지 못했습니다.",
    "native.auth.error.requestFailed": "Cloud 서비스가 이 요청을 완료하지 못했습니다.",
    "native.auth.error.outcomeUnknown": "작업이 완료되었을 수 있습니다. 결과를 확인한 후 다시 시도하세요."
  }
}"#;

/// The Header's workspace tools in a hosted project: the Computer button and
/// its preview, and the Agents entry with its list.
const CLOUD_HEADER_TOOLS_MESSAGES: &str = r#"{
  "en": {
    "native.computer.title": "Computer",
    "native.computer.open": "Open the computer",
    "native.computer.close": "Back to files",
    "native.agents.working": "{count} agents",
    "native.agents.active": "Working",
    "native.agents.thinking": "Thinking",
    "native.agents.doing.working": "is working",
    "native.agents.doing.thinking": "is thinking",
    "native.agents.doing.several": "are working",
    "native.agents.doing.done": "is done",
    "native.agents.empty": "No agents yet",
    "native.agents.ends": "Ends {date}",
    "native.agents.since": "Since {date}",
    "native.agents.viaLink": "Via link",
    "native.agents.invite": "Invite",
    "native.agents.watch": "Watch",
    "native.agents.removeConfirm": "Remove {name}?",
    "native.agents.removeDetail": "Loses project access"
  },
  "zh-Hans": {
    "native.computer.title": "电脑",
    "native.computer.open": "打开电脑",
    "native.computer.close": "回到文件",
    "native.agents.working": "{count} 个 Agent",
    "native.agents.active": "在工作",
    "native.agents.thinking": "在想",
    "native.agents.doing.working": "在工作",
    "native.agents.doing.thinking": "在想",
    "native.agents.doing.several": "在工作",
    "native.agents.doing.done": "忙完了",
    "native.agents.empty": "暂无 Agent",
    "native.agents.ends": "{date} 到期",
    "native.agents.since": "{date} 加入",
    "native.agents.viaLink": "链接加入",
    "native.agents.invite": "邀请",
    "native.agents.watch": "查看",
    "native.agents.removeConfirm": "移除 {name}？",
    "native.agents.removeDetail": "将失去此项目权限"
  },
  "ja": {
    "native.computer.title": "コンピューター",
    "native.computer.open": "コンピューターを開く",
    "native.computer.close": "ファイルに戻る",
    "native.agents.working": "{count} 個の Agent",
    "native.agents.active": "作業中",
    "native.agents.thinking": "考え中",
    "native.agents.doing.working": "作業中",
    "native.agents.doing.thinking": "考え中",
    "native.agents.doing.several": "作業中",
    "native.agents.doing.done": "完了",
    "native.agents.empty": "Agent はまだありません",
    "native.agents.ends": "{date} まで",
    "native.agents.since": "{date} から",
    "native.agents.viaLink": "リンク経由",
    "native.agents.invite": "招待",
    "native.agents.watch": "見る",
    "native.agents.removeConfirm": "{name} を削除しますか？",
    "native.agents.removeDetail": "アクセス権を失います"
  },
  "ko": {
    "native.computer.title": "컴퓨터",
    "native.computer.open": "컴퓨터 열기",
    "native.computer.close": "파일로 돌아가기",
    "native.agents.working": "Agent {count}개",
    "native.agents.active": "작업 중",
    "native.agents.thinking": "생각 중",
    "native.agents.doing.working": "작업 중",
    "native.agents.doing.thinking": "생각 중",
    "native.agents.doing.several": "작업 중",
    "native.agents.doing.done": "작업 완료",
    "native.agents.empty": "연결된 Agent 없음",
    "native.agents.ends": "{date} 만료",
    "native.agents.since": "{date}부터",
    "native.agents.viaLink": "링크로 참여",
    "native.agents.invite": "초대",
    "native.agents.watch": "보기",
    "native.agents.removeConfirm": "{name}을(를) 제거할까요?",
    "native.agents.removeDetail": "프로젝트 접근 권한이 사라집니다"
  },
  "es": {
    "native.computer.title": "Computadora",
    "native.computer.open": "Abrir la computadora",
    "native.computer.close": "Volver a los archivos",
    "native.agents.working": "{count} agents",
    "native.agents.active": "Activo",
    "native.agents.thinking": "Pensando",
    "native.agents.doing.working": "está trabajando",
    "native.agents.doing.thinking": "está pensando",
    "native.agents.doing.several": "están trabajando",
    "native.agents.doing.done": "terminó",
    "native.agents.empty": "Sin agents aún",
    "native.agents.ends": "Hasta {date}",
    "native.agents.since": "Desde {date}",
    "native.agents.viaLink": "Por enlace",
    "native.agents.invite": "Invitar",
    "native.agents.watch": "Ver",
    "native.agents.removeConfirm": "¿Quitar a {name}?",
    "native.agents.removeDetail": "Perderá acceso al proyecto"
  },
  "pt-BR": {
    "native.computer.title": "Computador",
    "native.computer.open": "Abrir o computador",
    "native.computer.close": "Voltar aos arquivos",
    "native.agents.working": "{count} agents",
    "native.agents.active": "Ativo",
    "native.agents.thinking": "Pensando",
    "native.agents.doing.working": "está trabalhando",
    "native.agents.doing.thinking": "está pensando",
    "native.agents.doing.several": "estão trabalhando",
    "native.agents.doing.done": "terminou",
    "native.agents.empty": "Nenhum agent ainda",
    "native.agents.ends": "Até {date}",
    "native.agents.since": "Desde {date}",
    "native.agents.viaLink": "Por link",
    "native.agents.invite": "Convidar",
    "native.agents.watch": "Ver",
    "native.agents.removeConfirm": "Remover {name}?",
    "native.agents.removeDetail": "Perderá acesso ao projeto"
  },
  "fr": {
    "native.computer.title": "Ordinateur",
    "native.computer.open": "Ouvrir l’ordinateur",
    "native.computer.close": "Revenir aux fichiers",
    "native.agents.working": "{count} agents",
    "native.agents.active": "En cours",
    "native.agents.thinking": "Réfléchit",
    "native.agents.doing.working": "travaille",
    "native.agents.doing.thinking": "réfléchit",
    "native.agents.doing.several": "travaillent",
    "native.agents.doing.done": "a terminé",
    "native.agents.empty": "Aucun agent",
    "native.agents.ends": "Jusqu’au {date}",
    "native.agents.since": "Depuis {date}",
    "native.agents.viaLink": "Par lien",
    "native.agents.invite": "Inviter",
    "native.agents.watch": "Voir",
    "native.agents.removeConfirm": "Retirer {name} ?",
    "native.agents.removeDetail": "Perdra l’accès au projet"
  },
  "de": {
    "native.computer.title": "Computer",
    "native.computer.open": "Computer öffnen",
    "native.computer.close": "Zurück zu den Dateien",
    "native.agents.working": "{count} Agents",
    "native.agents.active": "Aktiv",
    "native.agents.thinking": "Denkt nach",
    "native.agents.doing.working": "arbeitet",
    "native.agents.doing.thinking": "denkt nach",
    "native.agents.doing.several": "arbeiten",
    "native.agents.doing.done": "ist fertig",
    "native.agents.empty": "Noch keine Agents",
    "native.agents.ends": "Bis {date}",
    "native.agents.since": "Seit {date}",
    "native.agents.viaLink": "Per Link",
    "native.agents.invite": "Einladen",
    "native.agents.watch": "Ansehen",
    "native.agents.removeConfirm": "{name} entfernen?",
    "native.agents.removeDetail": "Verliert Projektzugriff"
  }
}"#;

const LAUNCHER_L1_MESSAGES: &str = r#"{
  "en": {
    "native.launcher.greeting": "Start a session",
    "native.launcher.greetingInProject": "Work in {project}",
    "native.launcher.askPlaceholder": "Ask {agent}…",
    "native.launcher.localAgents": "Local Agents",
    "native.launcher.openInTerminal": "Open in Terminal",
    "native.launcher.recent": "Recent",
    "native.launcher.allHistory": "All history"
  },
  "zh-Hans": {
    "native.launcher.greeting": "开始新会话",
    "native.launcher.greetingInProject": "在 {project} 中开始",
    "native.launcher.askPlaceholder": "向 {agent} 提问…",
    "native.launcher.localAgents": "本机 Agent",
    "native.launcher.openInTerminal": "在 Terminal 中打开",
    "native.launcher.recent": "最近",
    "native.launcher.allHistory": "全部历史"
  },
  "ja": {
    "native.launcher.greeting": "セッションを開始",
    "native.launcher.greetingInProject": "{project} で作業",
    "native.launcher.askPlaceholder": "{agent} に質問…",
    "native.launcher.localAgents": "ローカル Agent",
    "native.launcher.openInTerminal": "Terminal で開く",
    "native.launcher.recent": "最近",
    "native.launcher.allHistory": "すべての履歴"
  },
  "ko": {
    "native.launcher.greeting": "세션 시작",
    "native.launcher.greetingInProject": "{project}에서 작업",
    "native.launcher.askPlaceholder": "{agent}에게 질문…",
    "native.launcher.localAgents": "로컬 Agent",
    "native.launcher.openInTerminal": "Terminal에서 열기",
    "native.launcher.recent": "최근",
    "native.launcher.allHistory": "전체 기록"
  },
  "es": {
    "native.launcher.greeting": "Iniciar una sesión",
    "native.launcher.greetingInProject": "Trabajar en {project}",
    "native.launcher.askPlaceholder": "Pregunta a {agent}…",
    "native.launcher.localAgents": "Agents locales",
    "native.launcher.openInTerminal": "Abrir en Terminal",
    "native.launcher.recent": "Recientes",
    "native.launcher.allHistory": "Todo el historial"
  },
  "pt-BR": {
    "native.launcher.greeting": "Iniciar uma sessão",
    "native.launcher.greetingInProject": "Trabalhar em {project}",
    "native.launcher.askPlaceholder": "Pergunte ao {agent}…",
    "native.launcher.localAgents": "Agents locais",
    "native.launcher.openInTerminal": "Abrir no Terminal",
    "native.launcher.recent": "Recentes",
    "native.launcher.allHistory": "Todo o histórico"
  },
  "fr": {
    "native.launcher.greeting": "Démarrer une session",
    "native.launcher.greetingInProject": "Travailler dans {project}",
    "native.launcher.askPlaceholder": "Demander à {agent}…",
    "native.launcher.localAgents": "Agents locaux",
    "native.launcher.openInTerminal": "Ouvrir dans Terminal",
    "native.launcher.recent": "Récents",
    "native.launcher.allHistory": "Tout l’historique"
  },
  "de": {
    "native.launcher.greeting": "Sitzung starten",
    "native.launcher.greetingInProject": "In {project} arbeiten",
    "native.launcher.askPlaceholder": "{agent} fragen…",
    "native.launcher.localAgents": "Lokale Agents",
    "native.launcher.openInTerminal": "In Terminal öffnen",
    "native.launcher.recent": "Zuletzt verwendet",
    "native.launcher.allHistory": "Gesamter Verlauf"
  }
}"#;

const CLOUD_AGENT_MESSAGES: &str = r#"{
  "en": {
    "native.cloudAgent.modelUnconfigured": "No model is configured for this Cloud Agent yet.",
    "native.cloudAgent.projectNotReady": "This Cloud project is still getting ready for Cloud Agent. Try again shortly.",
    "native.cloudAgent.unavailable": "This Cloud Agent is paused or currently unavailable.",
    "native.cloudAgent.requestConflict": "This message conflicted with an earlier request. Send it again.",
    "native.cloudAgent.workspaceChanged": "This Cloud workspace changed or is not running. Reopen the project and try again.",
    "native.cloudAgent.serviceUnavailable": "Cloud Agent is currently unavailable on this service.",
    "native.cloudAgent.conflict": "Cloud Agent could not accept this request right now."
  },
  "zh-Hans": {
    "native.cloudAgent.modelUnconfigured": "该云端 Agent 尚未配置可用模型。",
    "native.cloudAgent.projectNotReady": "该云端项目正在初始化，请稍后再试。",
    "native.cloudAgent.unavailable": "该云端 Agent 已暂停或暂不可用。",
    "native.cloudAgent.requestConflict": "该消息与先前的请求冲突，请重新发送。",
    "native.cloudAgent.workspaceChanged": "云端工作区已变更或未运行，请重新打开项目后再试。",
    "native.cloudAgent.serviceUnavailable": "当前服务暂未启用或不可用云端 Agent。",
    "native.cloudAgent.conflict": "云端 Agent 暂时无法接受该请求，请查看诊断信息。"
  },
  "ja": {
    "native.cloudAgent.modelUnconfigured": "この Cloud Agent にはまだモデルが設定されていません。",
    "native.cloudAgent.projectNotReady": "このクラウドプロジェクトは準備中です。しばらくしてから再試行してください。",
    "native.cloudAgent.unavailable": "この Cloud Agent は一時停止中か利用できません。",
    "native.cloudAgent.requestConflict": "このメッセージは以前のリクエストと競合しました。もう一度送信してください。",
    "native.cloudAgent.workspaceChanged": "クラウドワークスペースが変更されたか実行中ではありません。プロジェクトを開き直して再試行してください。",
    "native.cloudAgent.serviceUnavailable": "このサービスでは現在 Cloud Agent を利用できません。",
    "native.cloudAgent.conflict": "Cloud Agent は現在このリクエストを受け付けられませんでした。"
  },
  "ko": {
    "native.cloudAgent.modelUnconfigured": "이 Cloud Agent에 아직 모델이 설정되지 않았습니다.",
    "native.cloudAgent.projectNotReady": "이 클라우드 프로젝트는 아직 준비 중입니다. 잠시 후 다시 시도하세요.",
    "native.cloudAgent.unavailable": "이 Cloud Agent는 일시 중지되었거나 현재 사용할 수 없습니다.",
    "native.cloudAgent.requestConflict": "이 메시지가 이전 요청과 충돌했습니다. 다시 보내세요.",
    "native.cloudAgent.workspaceChanged": "클라우드 워크스페이스가 변경되었거나 실행 중이 아닙니다. 프로젝트를 다시 연 후 시도하세요.",
    "native.cloudAgent.serviceUnavailable": "이 서비스에서는 현재 Cloud Agent를 사용할 수 없습니다.",
    "native.cloudAgent.conflict": "Cloud Agent가 현재 이 요청을 수락할 수 없습니다."
  },
  "es": {
    "native.cloudAgent.modelUnconfigured": "Aún no hay ningún modelo configurado para este agente en la nube.",
    "native.cloudAgent.projectNotReady": "Este proyecto en la nube todavía se está preparando. Inténtalo de nuevo en un momento.",
    "native.cloudAgent.unavailable": "Este agente en la nube está pausado o no está disponible.",
    "native.cloudAgent.requestConflict": "Este mensaje entró en conflicto con una solicitud anterior. Envíalo de nuevo.",
    "native.cloudAgent.workspaceChanged": "Este espacio de trabajo en la nube cambió o no está en ejecución. Vuelve a abrir el proyecto e inténtalo de nuevo.",
    "native.cloudAgent.serviceUnavailable": "El agente en la nube no está disponible en este servicio.",
    "native.cloudAgent.conflict": "El agente en la nube no pudo aceptar esta solicitud ahora mismo."
  },
  "pt-BR": {
    "native.cloudAgent.modelUnconfigured": "Nenhum modelo foi configurado para este agente na nuvem ainda.",
    "native.cloudAgent.projectNotReady": "Este projeto na nuvem ainda está sendo preparado. Tente novamente em instantes.",
    "native.cloudAgent.unavailable": "Este agente na nuvem está pausado ou indisponível no momento.",
    "native.cloudAgent.requestConflict": "Esta mensagem entrou em conflito com uma solicitação anterior. Envie novamente.",
    "native.cloudAgent.workspaceChanged": "Este espaço de trabalho na nuvem mudou ou não está em execução. Reabra o projeto e tente novamente.",
    "native.cloudAgent.serviceUnavailable": "O agente na nuvem está indisponível neste serviço no momento.",
    "native.cloudAgent.conflict": "O agente na nuvem não pôde aceitar esta solicitação agora."
  },
  "fr": {
    "native.cloudAgent.modelUnconfigured": "Aucun modèle n’est encore configuré pour cet agent cloud.",
    "native.cloudAgent.projectNotReady": "Ce projet cloud est encore en cours de préparation. Réessayez dans un instant.",
    "native.cloudAgent.unavailable": "Cet agent cloud est en pause ou momentanément indisponible.",
    "native.cloudAgent.requestConflict": "Ce message est en conflit avec une requête précédente. Renvoyez-le.",
    "native.cloudAgent.workspaceChanged": "Cet espace de travail cloud a changé ou ne fonctionne pas. Rouvrez le projet et réessayez.",
    "native.cloudAgent.serviceUnavailable": "L’agent cloud est actuellement indisponible sur ce service.",
    "native.cloudAgent.conflict": "L’agent cloud n’a pas pu accepter cette requête pour le moment."
  },
  "de": {
    "native.cloudAgent.modelUnconfigured": "Für diesen Cloud-Agent ist noch kein Modell konfiguriert.",
    "native.cloudAgent.projectNotReady": "Dieses Cloud-Projekt wird noch vorbereitet. Bitte versuchen Sie es gleich erneut.",
    "native.cloudAgent.unavailable": "Dieser Cloud-Agent ist pausiert oder derzeit nicht verfügbar.",
    "native.cloudAgent.requestConflict": "Diese Nachricht steht im Konflikt mit einer früheren Anfrage. Bitte erneut senden.",
    "native.cloudAgent.workspaceChanged": "Dieser Cloud-Arbeitsbereich hat sich geändert oder läuft nicht. Öffnen Sie das Projekt erneut und versuchen Sie es noch einmal.",
    "native.cloudAgent.serviceUnavailable": "Der Cloud-Agent ist auf diesem Dienst derzeit nicht verfügbar.",
    "native.cloudAgent.conflict": "Der Cloud-Agent konnte diese Anfrage gerade nicht annehmen."
  }
}"#;

const ISOLATED_AGENT_SANDBOXES_MESSAGES: &str = r#"{
  "en": {
    "settings.experimental.isolatedAgentSandboxes.title": "Isolated Agent sandboxes",
    "settings.experimental.isolatedAgentSandboxes.detail": "Show a per-project switch in Cloud Computer settings to run each external Agent in its own isolated sandbox mounted onto the shared workspace.",
    "cloud.settings.computer.isolatedAgents": "Isolated Agent sandboxes",
    "cloud.settings.computer.isolatedAgentsHelp": "Run each external Agent in its own isolated sandbox mounted onto this project's shared files. Applies to new Agent connections."
  },
  "es": {
    "settings.experimental.isolatedAgentSandboxes.title": "Sandboxes aislados para Agents",
    "settings.experimental.isolatedAgentSandboxes.detail": "Muestra un interruptor por proyecto en la configuración de Cloud Computer para ejecutar cada Agent externo en su propio sandbox aislado montado sobre el espacio compartido.",
    "cloud.settings.computer.isolatedAgents": "Sandboxes aislados para Agents",
    "cloud.settings.computer.isolatedAgentsHelp": "Ejecuta cada Agent externo en su propio sandbox aislado montado sobre los archivos compartidos del proyecto. Se aplica a nuevas conexiones."
  },
  "pt-BR": {
    "settings.experimental.isolatedAgentSandboxes.title": "Sandboxes isolados para Agents",
    "settings.experimental.isolatedAgentSandboxes.detail": "Mostra uma opção por projeto nas configurações do Cloud Computer para executar cada Agent externo em seu próprio sandbox isolado montado no workspace compartilhado.",
    "cloud.settings.computer.isolatedAgents": "Sandboxes isolados para Agents",
    "cloud.settings.computer.isolatedAgentsHelp": "Executa cada Agent externo em seu próprio sandbox isolado montado nos arquivos compartilhados do projeto. Aplica-se a novas conexões."
  },
  "fr": {
    "settings.experimental.isolatedAgentSandboxes.title": "Sandboxes isolés pour Agents",
    "settings.experimental.isolatedAgentSandboxes.detail": "Affiche une option par projet dans les paramètres Cloud Computer pour exécuter chaque Agent externe dans son propre sandbox isolé monté sur l'espace partagé.",
    "cloud.settings.computer.isolatedAgents": "Sandboxes isolés pour Agents",
    "cloud.settings.computer.isolatedAgentsHelp": "Exécute chaque Agent externe dans son propre sandbox isolé monté sur les fichiers partagés du projet. S'applique aux nouvelles connexions."
  },
  "de": {
    "settings.experimental.isolatedAgentSandboxes.title": "Isolierte Agent-Sandboxes",
    "settings.experimental.isolatedAgentSandboxes.detail": "Zeigt in den Cloud-Computer-Einstellungen einen projektspezifischen Schalter, um jeden externen Agent in einer eigenen isolierten Sandbox mit geteiltem Workspace auszuführen.",
    "cloud.settings.computer.isolatedAgents": "Isolierte Agent-Sandboxes",
    "cloud.settings.computer.isolatedAgentsHelp": "Führt jeden externen Agent in einer eigenen isolierten Sandbox aus, die auf die geteilten Projektdateien eingehängt ist. Gilt für neue Verbindungen."
  },
  "ja": {
    "settings.experimental.isolatedAgentSandboxes.title": "分離された Agent サンドボックス",
    "settings.experimental.isolatedAgentSandboxes.detail": "クラウドコンピューター設定にプロジェクト単位のスイッチを表示し、外部 Agent ごとに独立したサンドボックスから共有ワークスペースをマウントします。",
    "cloud.settings.computer.isolatedAgents": "分離された Agent サンドボックス",
    "cloud.settings.computer.isolatedAgentsHelp": "外部 Agent ごとに独立したサンドボックスを起動し、プロジェクトの共有ファイルをマウントします。次の接続から適用されます。"
  },
  "ko": {
    "settings.experimental.isolatedAgentSandboxes.title": "격리된 Agent 샌드박스",
    "settings.experimental.isolatedAgentSandboxes.detail": "클라우드 컴퓨터 설정에 프로젝트별 스위치를 표시하여 각 외부 Agent가 공유 워크스페이스를 마운트한 독립 샌드박스에서 실행되도록 합니다.",
    "cloud.settings.computer.isolatedAgents": "격리된 Agent 샌드박스",
    "cloud.settings.computer.isolatedAgentsHelp": "각 외부 Agent를 프로젝트 공유 파일이 마운트된 독립 샌드박스에서 실행합니다. 새 Agent 연결부터 적용됩니다."
  },
  "zh-Hans": {
    "settings.experimental.isolatedAgentSandboxes.title": "外部 Agent 独立沙盒",
    "settings.experimental.isolatedAgentSandboxes.detail": "在云电脑设置中显示项目级开关，让每个外部 Agent 在独立的云端沙盒中运行，并挂载共享工作区文件。",
    "cloud.settings.computer.isolatedAgents": "外部 Agent 独立沙盒",
    "cloud.settings.computer.isolatedAgentsHelp": "为每个外部 Agent 启动独立沙盒并挂载项目共享文件。开启后对后续外部 Agent 连接生效。"
  }
}"#;

const HIDDEN_HEADER_MESSAGES: &str = r#"{
  "en": {
    "settings.experimental.hiddenHeader.title": "Hide the Header",
    "settings.experimental.hiddenHeader.detail": "Project windows drop the bar along the top. The place and project move to the bottom of the sidebar; Changes and the Agent sit above the document."
  },
  "zh-Hans": {
    "settings.experimental.hiddenHeader.title": "隐藏 Header",
    "settings.experimental.hiddenHeader.detail": "项目窗口不再显示顶部的整条 Header。位置和项目移到侧栏左下角，更改和 Agent 等按钮移到文档上方。"
  },
  "ja": {
    "settings.experimental.hiddenHeader.title": "Header を隠す",
    "settings.experimental.hiddenHeader.detail": "プロジェクトウィンドウ上部のバーをなくします。場所とプロジェクトはサイドバーの下部へ、変更や Agent などのボタンはドキュメントの上へ移ります。"
  },
  "ko": {
    "settings.experimental.hiddenHeader.title": "Header 숨기기",
    "settings.experimental.hiddenHeader.detail": "프로젝트 창 상단의 막대를 없앱니다. 위치와 프로젝트는 사이드바 아래로, 변경 사항과 Agent 등의 버튼은 문서 위로 옮겨집니다."
  },
  "es": {
    "settings.experimental.hiddenHeader.title": "Ocultar el Header",
    "settings.experimental.hiddenHeader.detail": "Las ventanas de proyecto pierden la barra superior. El lugar y el proyecto pasan al pie de la barra lateral; Cambios y el Agent quedan sobre el documento."
  },
  "pt-BR": {
    "settings.experimental.hiddenHeader.title": "Ocultar o Header",
    "settings.experimental.hiddenHeader.detail": "As janelas de projeto deixam de ter a barra superior. O local e o projeto vão para a base da barra lateral; Alterações e o Agent ficam acima do documento."
  },
  "fr": {
    "settings.experimental.hiddenHeader.title": "Masquer le Header",
    "settings.experimental.hiddenHeader.detail": "Les fenêtres de projet perdent la barre du haut. L’emplacement et le projet passent en bas de la barre latérale ; Modifications et l’Agent se placent au-dessus du document."
  },
  "de": {
    "settings.experimental.hiddenHeader.title": "Header ausblenden",
    "settings.experimental.hiddenHeader.detail": "Projektfenster verlieren die Leiste oben. Ort und Projekt wandern ans Ende der Seitenleiste; Änderungen und der Agent stehen über dem Dokument."
  }
}"#;

const HOME_SPACE_LAYOUT_MESSAGES: &str = r#"{
  "en": {
    "settings.experimental.homeSpaceLayout.title": "Home space layout",
    "settings.experimental.homeSpaceLayout.detail": "Switch Home between Arc-style horizontal swipe Spaces (Default), single-row minimal Tabs, or legacy stacked groups.",
    "settings.experimental.homeSpaceLayout.classic": "Stacked",
    "settings.experimental.homeSpaceLayout.arc": "Arc (Default)",
    "settings.experimental.homeSpaceLayout.tabs": "Tabs",
    "settings.experimental.hideHomeViewControls.title": "Hide Home view & sort buttons",
    "settings.experimental.hideHomeViewControls.detail": "Hide the Grid/List layout and sort controls on Home for a quieter canvas.",
    "home.menu.addActions": "New or import",
    "home.menu.viewOptions": "View & sort",
    "home.menu.spaceSettings": "Space settings…",
    "home.dock.prevSpace": "Previous space",
    "home.dock.nextSpace": "Next space",
    "home.dock.signInCloud": "Sign in for Cloud",
    "home.create.startWithAgent": "Start with Agent",
    "home.project.moveTo": "Move to",
    "home.create.openFolder": "Open folder",
    "home.create.submit": "Create",
    "home.create.import": "Import",
    "settings.experimental.startWithAgent.title": "Start with an Agent",
    "settings.experimental.startWithAgent.detail": "When creating a project on this computer, offer to start from a detected Local Agent (Claude Code, Codex…) with a first prompt.",
    "home.spaceColor.title": "Space color",
    "home.spaceColor.none": "Neutral",
    "home.spaceColor.blue": "Blue",
    "home.spaceColor.violet": "Violet",
    "home.spaceColor.sage": "Sage",
    "home.spaceColor.sand": "Sand",
    "home.spaceColor.rose": "Rose",
    "home.spaceColor.slate": "Slate"
  },
  "zh-Hans": {
    "settings.experimental.homeSpaceLayout.title": "Home 空间切换布局",
    "settings.experimental.homeSpaceLayout.detail": "在 Arc 左右滑动空间（默认）、极简单层标签与经典全量平铺之间切换。",
    "settings.experimental.homeSpaceLayout.classic": "经典平铺",
    "settings.experimental.homeSpaceLayout.arc": "Arc 滑动（默认）",
    "settings.experimental.homeSpaceLayout.tabs": "极简标签",
    "settings.experimental.hideHomeViewControls.title": "隐藏 Home 视图与排序按钮",
    "settings.experimental.hideHomeViewControls.detail": "隐藏 Home 页上的网格/列表排布与排序按钮，画面更克制简洁。",
    "home.menu.addActions": "新建或导入",
    "home.menu.viewOptions": "视图与排序",
    "home.menu.spaceSettings": "空间设置…",
    "home.dock.prevSpace": "上一个空间",
    "home.dock.nextSpace": "下一个空间",
    "home.dock.signInCloud": "登录云端空间",
    "home.create.startWithAgent": "用 Agent 开始",
    "home.project.moveTo": "移动到",
    "home.create.openFolder": "打开文件夹",
    "home.create.submit": "创建",
    "home.create.import": "导入",
    "settings.experimental.startWithAgent.title": "用 Agent 开始新项目",
    "settings.experimental.startWithAgent.detail": "在本机新建项目时，提供“用已检测到的本地 Agent（Claude Code、Codex 等）从一句话开始”的入口。",
    "home.spaceColor.title": "空间色调",
    "home.spaceColor.none": "无染色",
    "home.spaceColor.blue": "雾蓝",
    "home.spaceColor.violet": "熏紫",
    "home.spaceColor.sage": "鼠尾草绿",
    "home.spaceColor.sand": "暖沙",
    "home.spaceColor.rose": "干玫瑰",
    "home.spaceColor.slate": "岩灰"
  },
  "ja": {
    "settings.experimental.homeSpaceLayout.title": "Home スペース切替レイアウト",
    "settings.experimental.homeSpaceLayout.detail": "Arc 風横スワイプ（デフォルト）、1行ミニマルタブ、従来の縦並びを切り替えます。",
    "settings.experimental.homeSpaceLayout.classic": "縦並び",
    "settings.experimental.homeSpaceLayout.arc": "Arc（デフォルト）",
    "settings.experimental.homeSpaceLayout.tabs": "タブ",
    "settings.experimental.hideHomeViewControls.title": "Home の表示・並び替えボタンを隠す",
    "settings.experimental.hideHomeViewControls.detail": "Home のグリッド/リスト切替と並び替えボタンを非表示にします。",
    "home.menu.addActions": "新規作成・インポート",
    "home.menu.viewOptions": "表示と並び替え",
    "home.menu.spaceSettings": "スペース設定…",
    "home.dock.prevSpace": "前のスペース",
    "home.dock.nextSpace": "次のスペース",
    "home.dock.signInCloud": "クラウドにサインイン",
    "home.create.startWithAgent": "Agent で始める",
    "home.project.moveTo": "移動先",
    "home.create.openFolder": "フォルダを開く",
    "home.create.submit": "作成",
    "home.create.import": "インポート",
    "settings.experimental.startWithAgent.title": "Agent でプロジェクトを始める",
    "settings.experimental.startWithAgent.detail": "このコンピュータで新規作成するとき、検出されたローカル Agent（Claude Code、Codex など）で最初の指示から始める選択肢を表示します。",
    "home.spaceColor.title": "スペースの色",
    "home.spaceColor.none": "ニュートラル",
    "home.spaceColor.blue": "ブルー",
    "home.spaceColor.violet": "バイオレット",
    "home.spaceColor.sage": "セージ",
    "home.spaceColor.sand": "サンド",
    "home.spaceColor.rose": "ローズ",
    "home.spaceColor.slate": "スレート"
  },
  "ko": {
    "settings.experimental.homeSpaceLayout.title": "Home 스페이스 전환 레이아웃",
    "settings.experimental.homeSpaceLayout.detail": "Arc 스타일 좌우 스와이프(기본), 한 줄 미니멀 탭, 기존 세로 목록 중 선택합니다.",
    "settings.experimental.homeSpaceLayout.classic": "세로 목록",
    "settings.experimental.homeSpaceLayout.arc": "Arc (기본)",
    "settings.experimental.homeSpaceLayout.tabs": "탭",
    "settings.experimental.hideHomeViewControls.title": "Home 보기 및 정렬 버튼 숨기기",
    "settings.experimental.hideHomeViewControls.detail": "Home 화면의 그리드/목록 전환 및 정렬 버튼을 숨깁니다.",
    "home.menu.addActions": "새로 만들기 및 가져오기",
    "home.menu.viewOptions": "보기 및 정렬",
    "home.menu.spaceSettings": "스페이스 설정…",
    "home.dock.prevSpace": "이전 스페이스",
    "home.dock.nextSpace": "다음 스페이스",
    "home.dock.signInCloud": "클라우드 로그인",
    "home.create.startWithAgent": "Agent로 시작",
    "home.project.moveTo": "이동",
    "home.create.openFolder": "폴더 열기",
    "home.create.submit": "만들기",
    "home.create.import": "가져오기",
    "settings.experimental.startWithAgent.title": "Agent로 프로젝트 시작",
    "settings.experimental.startWithAgent.detail": "이 컴퓨터에서 프로젝트를 만들 때 감지된 로컬 Agent(Claude Code, Codex 등)로 첫 지시부터 시작하는 옵션을 표시합니다.",
    "home.spaceColor.title": "스페이스 색상",
    "home.spaceColor.none": "무채색",
    "home.spaceColor.blue": "블루",
    "home.spaceColor.violet": "바이올렛",
    "home.spaceColor.sage": "세이지",
    "home.spaceColor.sand": "샌드",
    "home.spaceColor.rose": "로즈",
    "home.spaceColor.slate": "슬레이트"
  },
  "es": {
    "settings.experimental.homeSpaceLayout.title": "Diseño de espacios en Inicio",
    "settings.experimental.homeSpaceLayout.detail": "Cambia entre espacios deslizables estilo Arc (predeterminado), pestañas mínimas o grupos apilados.",
    "settings.experimental.homeSpaceLayout.classic": "Apilado",
    "settings.experimental.homeSpaceLayout.arc": "Arc (Predet.)",
    "settings.experimental.homeSpaceLayout.tabs": "Pestañas",
    "settings.experimental.hideHomeViewControls.title": "Ocultar vista y orden en Inicio",
    "settings.experimental.hideHomeViewControls.detail": "Oculta los botones de cuadrícula/lista y ordenación en la página de Inicio.",
    "home.menu.addActions": "Nuevo o importar",
    "home.menu.viewOptions": "Vista y orden",
    "home.menu.spaceSettings": "Ajustes del espacio…",
    "home.dock.prevSpace": "Espacio anterior",
    "home.dock.nextSpace": "Siguiente espacio",
    "home.dock.signInCloud": "Inicia sesión para la nube",
    "home.create.startWithAgent": "Empezar con un Agent",
    "home.project.moveTo": "Mover a",
    "home.create.openFolder": "Abrir carpeta",
    "home.create.submit": "Crear",
    "home.create.import": "Importar",
    "settings.experimental.startWithAgent.title": "Empezar proyectos con un Agent",
    "settings.experimental.startWithAgent.detail": "Al crear un proyecto en este equipo, ofrece empezar con un Agent local detectado (Claude Code, Codex…) a partir de una primera instrucción.",
    "home.spaceColor.title": "Color del espacio",
    "home.spaceColor.none": "Neutro",
    "home.spaceColor.blue": "Azul",
    "home.spaceColor.violet": "Violeta",
    "home.spaceColor.sage": "Salvia",
    "home.spaceColor.sand": "Arena",
    "home.spaceColor.rose": "Rosa",
    "home.spaceColor.slate": "Pizarra"
  },
  "pt-BR": {
    "settings.experimental.homeSpaceLayout.title": "Layout de espaços no Início",
    "settings.experimental.homeSpaceLayout.detail": "Alterne entre espaços deslizáveis estilo Arc (padrão), abas mínimas ou grupos empilhados.",
    "settings.experimental.homeSpaceLayout.classic": "Empilhado",
    "settings.experimental.homeSpaceLayout.arc": "Arc (Padrão)",
    "settings.experimental.homeSpaceLayout.tabs": "Abas",
    "settings.experimental.hideHomeViewControls.title": "Ocultar visualização e ordenação no Início",
    "settings.experimental.hideHomeViewControls.detail": "Oculta os controles de grade/lista e ordenação na página inicial.",
    "home.menu.addActions": "Novo ou importar",
    "home.menu.viewOptions": "Visualização e ordem",
    "home.menu.spaceSettings": "Configurações do espaço…",
    "home.dock.prevSpace": "Espaço anterior",
    "home.dock.nextSpace": "Próximo espaço",
    "home.dock.signInCloud": "Entrar para a nuvem",
    "home.create.startWithAgent": "Começar com um Agent",
    "home.project.moveTo": "Mover para",
    "home.create.openFolder": "Abrir pasta",
    "home.create.submit": "Criar",
    "home.create.import": "Importar",
    "settings.experimental.startWithAgent.title": "Começar projetos com um Agent",
    "settings.experimental.startWithAgent.detail": "Ao criar um projeto neste computador, oferece começar com um Agent local detectado (Claude Code, Codex…) a partir de uma primeira instrução.",
    "home.spaceColor.title": "Cor do espaço",
    "home.spaceColor.none": "Neutro",
    "home.spaceColor.blue": "Azul",
    "home.spaceColor.violet": "Violeta",
    "home.spaceColor.sage": "Sálvia",
    "home.spaceColor.sand": "Areia",
    "home.spaceColor.rose": "Rosa",
    "home.spaceColor.slate": "Ardósia"
  },
  "fr": {
    "settings.experimental.homeSpaceLayout.title": "Disposition des espaces sur l’accueil",
    "settings.experimental.homeSpaceLayout.detail": "Basculez entre les espaces glissants façon Arc (défaut), les onglets minimalistes ou les groupes empilés.",
    "settings.experimental.homeSpaceLayout.classic": "Empilé",
    "settings.experimental.homeSpaceLayout.arc": "Arc (Défaut)",
    "settings.experimental.homeSpaceLayout.tabs": "Onglets",
    "settings.experimental.hideHomeViewControls.title": "Masquer les boutons de vue et de tri sur l’accueil",
    "settings.experimental.hideHomeViewControls.detail": "Masque les contrôles grille/liste et de tri sur la page d’accueil.",
    "home.menu.addActions": "Nouveau ou importer",
    "home.menu.viewOptions": "Vue et tri",
    "home.menu.spaceSettings": "Paramètres de l’espace…",
    "home.dock.prevSpace": "Espace précédent",
    "home.dock.nextSpace": "Espace suivant",
    "home.dock.signInCloud": "Se connecter au cloud",
    "home.create.startWithAgent": "Commencer avec un Agent",
    "home.project.moveTo": "Déplacer vers",
    "home.create.openFolder": "Ouvrir un dossier",
    "home.create.submit": "Créer",
    "home.create.import": "Importer",
    "settings.experimental.startWithAgent.title": "Démarrer des projets avec un Agent",
    "settings.experimental.startWithAgent.detail": "Lors de la création d’un projet sur cet ordinateur, propose de démarrer avec un Agent local détecté (Claude Code, Codex…) à partir d’une première consigne.",
    "home.spaceColor.title": "Teinte de l’espace",
    "home.spaceColor.none": "Neutre",
    "home.spaceColor.blue": "Bleu",
    "home.spaceColor.violet": "Violet",
    "home.spaceColor.sage": "Sauge",
    "home.spaceColor.sand": "Sable",
    "home.spaceColor.rose": "Rose",
    "home.spaceColor.slate": "Ardoise"
  },
  "de": {
    "settings.experimental.homeSpaceLayout.title": "Startseiten-Space-Layout",
    "settings.experimental.homeSpaceLayout.detail": "Wechsle zwischen horizontal wischbaren Arc-Spaces (Standard), einzeiligen Minimal-Tabs oder gestapelten Gruppen.",
    "settings.experimental.homeSpaceLayout.classic": "Gestapelt",
    "settings.experimental.homeSpaceLayout.arc": "Arc (Standard)",
    "settings.experimental.homeSpaceLayout.tabs": "Tabs",
    "settings.experimental.hideHomeViewControls.title": "Ansichts- & Sortierbuttons auf Startseite ausblenden",
    "settings.experimental.hideHomeViewControls.detail": "Blendet Raster-/Listenansicht und Sortierbuttons auf der Startseite aus.",
    "home.menu.addActions": "Neu oder importieren",
    "home.menu.viewOptions": "Ansicht & Sortierung",
    "home.menu.spaceSettings": "Space-Einstellungen…",
    "home.dock.prevSpace": "Vorheriger Space",
    "home.dock.nextSpace": "Nächster Space",
    "home.dock.signInCloud": "Für Cloud anmelden",
    "home.create.startWithAgent": "Mit Agent starten",
    "home.project.moveTo": "Verschieben nach",
    "home.create.openFolder": "Ordner öffnen",
    "home.create.submit": "Erstellen",
    "home.create.import": "Importieren",
    "settings.experimental.startWithAgent.title": "Projekte mit einem Agent starten",
    "settings.experimental.startWithAgent.detail": "Beim Erstellen eines Projekts auf diesem Computer wird angeboten, mit einem erkannten lokalen Agent (Claude Code, Codex …) und einer ersten Anweisung zu starten.",
    "home.spaceColor.title": "Space-Farbe",
    "home.spaceColor.none": "Neutral",
    "home.spaceColor.blue": "Blau",
    "home.spaceColor.violet": "Violett",
    "home.spaceColor.sage": "Salbei",
    "home.spaceColor.sand": "Sand",
    "home.spaceColor.rose": "Rosé",
    "home.spaceColor.slate": "Schiefer"
  }
}"#;

const LEFT_SIDEBAR_FEATURE_MESSAGES: &str = r#"{
  "en": {
    "settings.experimental.groups.leftSidebar": "Left Sidebar Features",
    "settings.experimental.leftSidebarLayout.title": "Sidebar layout",
    "settings.experimental.leftSidebarLayout.default": "Default",
    "settings.experimental.leftSidebarLayout.computerRail": "Rail",
    "settings.experimental.leftSidebarLayout.computerGrid": "Grid",
    "settings.experimental.leftSidebarLayout.machineSections": "Sections",
    "settings.experimental.leftSidebarLayout.twoLine": "Two-line",
    "settings.experimental.leftSidebarComputerLogo.title": "Computer logo",
    "settings.experimental.leftSidebarComputerLogo.show": "Show",
    "settings.experimental.leftSidebarComputerLogo.hide": "Hide",
    "settings.experimental.leftSidebarSectionCap.title": "Chats per computer",
    "settings.experimental.leftSidebarSectionCap.preview": "Top 3",
    "settings.experimental.leftSidebarSectionCap.all": "All",
    "settings.experimental.leftSidebarRailRowStyle.title": "Single-computer rows",
    "settings.experimental.leftSidebarRailRowStyle.single": "Single-line",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "Two-line",
    "settings.experimental.leftSidebarCardMark.title": "Multi-session card mark",
    "settings.experimental.leftSidebarCardMark.detail": "How a left-sidebar card holding multiple split chats draws its leading mark: a color-coded split minimap (Default), or a corner split badge on the active Agent mark.",
    "settings.experimental.leftSidebarCardMark.minimap": "Split minimap (Default)",
    "settings.experimental.leftSidebarCardMark.badge": "Badge",
    "puppytwo.sidebar.showMoreCount": "{count} more",
    "puppytwo.sidebar.computers": "Computers",
    "puppytwo.sidebar.showLess": "Show less",
    "puppytwo.sidebar.statusRunning": "Working",
    "puppytwo.sidebar.statusWaiting": "Needs approval",
    "puppytwo.sidebar.statusFailed": "Failed"
  },
  "zh-Hans": {
    "settings.experimental.groups.leftSidebar": "左侧栏功能",
    "settings.experimental.leftSidebarLayout.title": "左侧栏排版",
    "settings.experimental.leftSidebarLayout.default": "默认",
    "settings.experimental.leftSidebarLayout.computerRail": "电脑竖栏",
    "settings.experimental.leftSidebarLayout.computerGrid": "电脑格",
    "settings.experimental.leftSidebarLayout.machineSections": "电脑分区",
    "settings.experimental.leftSidebarLayout.twoLine": "双行视图",
    "settings.experimental.leftSidebarComputerLogo.title": "电脑图标",
    "settings.experimental.leftSidebarComputerLogo.show": "显示",
    "settings.experimental.leftSidebarComputerLogo.hide": "隐藏",
    "settings.experimental.leftSidebarSectionCap.title": "每台电脑显示数量",
    "settings.experimental.leftSidebarSectionCap.preview": "默认 3 条",
    "settings.experimental.leftSidebarSectionCap.all": "全部",
    "settings.experimental.leftSidebarRailRowStyle.title": "单机列表样式",
    "settings.experimental.leftSidebarRailRowStyle.single": "单行",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "双行",
    "settings.experimental.leftSidebarCardMark.title": "多对话卡片标记",
    "settings.experimental.leftSidebarCardMark.detail": "左侧栏中一张卡片包含多个分屏对话时的前置标记样式：显示按 Agent 品牌着色的分屏小地图（默认），或在当前 Agent 标记右下角贴分屏小牌。",
    "settings.experimental.leftSidebarCardMark.minimap": "分屏小地图（默认）",
    "settings.experimental.leftSidebarCardMark.badge": "角标小牌",
    "puppytwo.sidebar.showMoreCount": "还有 {count} 条",
    "puppytwo.sidebar.computers": "电脑",
    "puppytwo.sidebar.showLess": "收起",
    "puppytwo.sidebar.statusRunning": "进行中",
    "puppytwo.sidebar.statusWaiting": "等你批准",
    "puppytwo.sidebar.statusFailed": "失败"
  },
  "ja": {
    "settings.experimental.groups.leftSidebar": "左サイドバー機能",
    "settings.experimental.leftSidebarLayout.title": "サイドバーのレイアウト",
    "settings.experimental.leftSidebarLayout.default": "デフォルト",
    "settings.experimental.leftSidebarLayout.computerRail": "レール",
    "settings.experimental.leftSidebarLayout.computerGrid": "グリッド",
    "settings.experimental.leftSidebarLayout.machineSections": "セクション",
    "settings.experimental.leftSidebarLayout.twoLine": "2行ビュー",
    "settings.experimental.leftSidebarComputerLogo.title": "コンピューターアイコン",
    "settings.experimental.leftSidebarComputerLogo.show": "表示",
    "settings.experimental.leftSidebarComputerLogo.hide": "非表示",
    "settings.experimental.leftSidebarSectionCap.title": "コンピューターごとの表示件数",
    "settings.experimental.leftSidebarSectionCap.preview": "最新 3 件",
    "settings.experimental.leftSidebarSectionCap.all": "すべて",
    "settings.experimental.leftSidebarRailRowStyle.title": "単一コンピューター行スタイル",
    "settings.experimental.leftSidebarRailRowStyle.single": "1行",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "2行",
    "settings.experimental.leftSidebarCardMark.title": "複数会話カードのマーク",
    "settings.experimental.leftSidebarCardMark.detail": "複数の分割チャットを含む左サイドバーカードの先頭マーク表示：ブランド色分けの分割ミニマップ（デフォルト）または Agent マーク右下の分割バッジ。",
    "settings.experimental.leftSidebarCardMark.minimap": "分割ミニマップ（デフォルト）",
    "settings.experimental.leftSidebarCardMark.badge": "バッジ",
    "puppytwo.sidebar.showMoreCount": "他 {count} 件",
    "puppytwo.sidebar.computers": "コンピューター",
    "puppytwo.sidebar.showLess": "折りたたむ",
    "puppytwo.sidebar.statusRunning": "実行中",
    "puppytwo.sidebar.statusWaiting": "承認待ち",
    "puppytwo.sidebar.statusFailed": "失敗"
  },
  "ko": {
    "settings.experimental.groups.leftSidebar": "왼쪽 사이드바 기능",
    "settings.experimental.leftSidebarLayout.title": "사이드바 레이아웃",
    "settings.experimental.leftSidebarLayout.default": "기본",
    "settings.experimental.leftSidebarLayout.computerRail": "레일",
    "settings.experimental.leftSidebarLayout.computerGrid": "그리드",
    "settings.experimental.leftSidebarLayout.machineSections": "섹션",
    "settings.experimental.leftSidebarLayout.twoLine": "두 줄 보기",
    "settings.experimental.leftSidebarComputerLogo.title": "컴퓨터 아이콘",
    "settings.experimental.leftSidebarComputerLogo.show": "표시",
    "settings.experimental.leftSidebarComputerLogo.hide": "숨기기",
    "settings.experimental.leftSidebarSectionCap.title": "컴퓨터별 표시 개수",
    "settings.experimental.leftSidebarSectionCap.preview": "최근 3개",
    "settings.experimental.leftSidebarSectionCap.all": "전체",
    "settings.experimental.leftSidebarRailRowStyle.title": "단일 컴퓨터 행 스타일",
    "settings.experimental.leftSidebarRailRowStyle.single": "한 줄",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "두 줄",
    "settings.experimental.leftSidebarCardMark.title": "다중 대화 카드 마크",
    "settings.experimental.leftSidebarCardMark.detail": "여러 분할 대화가 담긴 왼쪽 사이드바 카드의 앞쪽 마크 스타일: 브랜드 색상의 분할 미니맵(기본) 또는 활성 Agent 마크 모서리의 분할 배지.",
    "settings.experimental.leftSidebarCardMark.minimap": "분할 미니맵 (기본)",
    "settings.experimental.leftSidebarCardMark.badge": "배지",
    "puppytwo.sidebar.showMoreCount": "{count}개 더 보기",
    "puppytwo.sidebar.computers": "컴퓨터",
    "puppytwo.sidebar.showLess": "접기",
    "puppytwo.sidebar.statusRunning": "진행 중",
    "puppytwo.sidebar.statusWaiting": "승인 대기",
    "puppytwo.sidebar.statusFailed": "실패"
  },
  "es": {
    "settings.experimental.groups.leftSidebar": "Funciones de la barra lateral izquierda",
    "settings.experimental.leftSidebarLayout.title": "Diseño de la barra lateral",
    "settings.experimental.leftSidebarLayout.default": "Predeterminado",
    "settings.experimental.leftSidebarLayout.computerRail": "Barra",
    "settings.experimental.leftSidebarLayout.computerGrid": "Cuadrícula",
    "settings.experimental.leftSidebarLayout.machineSections": "Secciones",
    "settings.experimental.leftSidebarLayout.twoLine": "Vista de dos líneas",
    "settings.experimental.leftSidebarComputerLogo.title": "Icono de equipo",
    "settings.experimental.leftSidebarComputerLogo.show": "Mostrar",
    "settings.experimental.leftSidebarComputerLogo.hide": "Ocultar",
    "settings.experimental.leftSidebarSectionCap.title": "Chats por equipo",
    "settings.experimental.leftSidebarSectionCap.preview": "3 recientes",
    "settings.experimental.leftSidebarSectionCap.all": "Todos",
    "settings.experimental.leftSidebarRailRowStyle.title": "Filas por equipo",
    "settings.experimental.leftSidebarRailRowStyle.single": "Una línea",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "Dos líneas",
    "settings.experimental.leftSidebarCardMark.title": "Marca de tarjeta multisesión",
    "settings.experimental.leftSidebarCardMark.detail": "Cómo se dibuja la marca inicial de una tarjeta con varios chats divididos: minimapa de división por color (predeterminado) o insignia de división en la esquina del Agent activo.",
    "settings.experimental.leftSidebarCardMark.minimap": "Minimapa (Predet.)",
    "settings.experimental.leftSidebarCardMark.badge": "Insignia",
    "puppytwo.sidebar.showMoreCount": "{count} más",
    "puppytwo.sidebar.computers": "Equipos",
    "puppytwo.sidebar.showLess": "Mostrar menos",
    "puppytwo.sidebar.statusRunning": "En curso",
    "puppytwo.sidebar.statusWaiting": "Requiere aprobación",
    "puppytwo.sidebar.statusFailed": "Error"
  },
  "pt-BR": {
    "settings.experimental.groups.leftSidebar": "Recursos da barra lateral esquerda",
    "settings.experimental.leftSidebarLayout.title": "Layout da barra lateral",
    "settings.experimental.leftSidebarLayout.default": "Padrão",
    "settings.experimental.leftSidebarLayout.computerRail": "Trilho",
    "settings.experimental.leftSidebarLayout.computerGrid": "Grade",
    "settings.experimental.leftSidebarLayout.machineSections": "Seções",
    "settings.experimental.leftSidebarLayout.twoLine": "Visualização em duas linhas",
    "settings.experimental.leftSidebarComputerLogo.title": "Ícone do computador",
    "settings.experimental.leftSidebarComputerLogo.show": "Mostrar",
    "settings.experimental.leftSidebarComputerLogo.hide": "Ocultar",
    "settings.experimental.leftSidebarSectionCap.title": "Chats por computador",
    "settings.experimental.leftSidebarSectionCap.preview": "3 recentes",
    "settings.experimental.leftSidebarSectionCap.all": "Todos",
    "settings.experimental.leftSidebarRailRowStyle.title": "Linhas por computador",
    "settings.experimental.leftSidebarRailRowStyle.single": "Uma linha",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "Duas linhas",
    "settings.experimental.leftSidebarCardMark.title": "Marca de cartão multissessão",
    "settings.experimental.leftSidebarCardMark.detail": "Como um cartão da barra lateral esquerda com vários chats divididos exibe sua marca: minimapa colorido da divisão (padrão) ou selo de divisão no canto do Agent ativo.",
    "settings.experimental.leftSidebarCardMark.minimap": "Minimapa (Padrão)",
    "settings.experimental.leftSidebarCardMark.badge": "Selo",
    "puppytwo.sidebar.showMoreCount": "{count} mais",
    "puppytwo.sidebar.computers": "Computadores",
    "puppytwo.sidebar.showLess": "Mostrar menos",
    "puppytwo.sidebar.statusRunning": "Em andamento",
    "puppytwo.sidebar.statusWaiting": "Aguardando aprovação",
    "puppytwo.sidebar.statusFailed": "Falhou"
  },
  "fr": {
    "settings.experimental.groups.leftSidebar": "Fonctions de la barre latérale gauche",
    "settings.experimental.leftSidebarLayout.title": "Disposition de la barre latérale",
    "settings.experimental.leftSidebarLayout.default": "Par défaut",
    "settings.experimental.leftSidebarLayout.computerRail": "Rail",
    "settings.experimental.leftSidebarLayout.computerGrid": "Grille",
    "settings.experimental.leftSidebarLayout.machineSections": "Sections",
    "settings.experimental.leftSidebarLayout.twoLine": "Vue sur deux lignes",
    "settings.experimental.leftSidebarComputerLogo.title": "Icône d’ordinateur",
    "settings.experimental.leftSidebarComputerLogo.show": "Afficher",
    "settings.experimental.leftSidebarComputerLogo.hide": "Masquer",
    "settings.experimental.leftSidebarSectionCap.title": "Discussions par ordinateur",
    "settings.experimental.leftSidebarSectionCap.preview": "3 récentes",
    "settings.experimental.leftSidebarSectionCap.all": "Toutes",
    "settings.experimental.leftSidebarRailRowStyle.title": "Style des lignes",
    "settings.experimental.leftSidebarRailRowStyle.single": "Une ligne",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "Deux lignes",
    "settings.experimental.leftSidebarCardMark.title": "Marque des cartes multisessions",
    "settings.experimental.leftSidebarCardMark.detail": "Style de marque pour une carte contenant plusieurs discussions scindées : mini-carte colorée par Agent (défaut) ou badge de division dans le coin de l’Agent actif.",
    "settings.experimental.leftSidebarCardMark.minimap": "Mini-carte (Défaut)",
    "settings.experimental.leftSidebarCardMark.badge": "Badge",
    "puppytwo.sidebar.showMoreCount": "{count} de plus",
    "puppytwo.sidebar.computers": "Ordinateurs",
    "puppytwo.sidebar.showLess": "Réduire",
    "puppytwo.sidebar.statusRunning": "En cours",
    "puppytwo.sidebar.statusWaiting": "Validation requise",
    "puppytwo.sidebar.statusFailed": "Échec"
  },
  "de": {
    "settings.experimental.groups.leftSidebar": "Linke Seitenleiste",
    "settings.experimental.leftSidebarLayout.title": "Seitenleisten-Layout",
    "settings.experimental.leftSidebarLayout.default": "Standard",
    "settings.experimental.leftSidebarLayout.computerRail": "Leiste",
    "settings.experimental.leftSidebarLayout.computerGrid": "Raster",
    "settings.experimental.leftSidebarLayout.machineSections": "Abschnitte",
    "settings.experimental.leftSidebarLayout.twoLine": "Zweizeilige Ansicht",
    "settings.experimental.leftSidebarComputerLogo.title": "Computer-Symbol",
    "settings.experimental.leftSidebarComputerLogo.show": "Anzeigen",
    "settings.experimental.leftSidebarComputerLogo.hide": "Ausblenden",
    "settings.experimental.leftSidebarSectionCap.title": "Chats pro Computer",
    "settings.experimental.leftSidebarSectionCap.preview": "Top 3",
    "settings.experimental.leftSidebarSectionCap.all": "Alle",
    "settings.experimental.leftSidebarRailRowStyle.title": "Zeilenstil",
    "settings.experimental.leftSidebarRailRowStyle.single": "Einzeilig",
    "settings.experimental.leftSidebarRailRowStyle.twoLine": "Zweizeilig",
    "settings.experimental.leftSidebarCardMark.title": "Mehrfach-Chat-Kartenmarkierung",
    "settings.experimental.leftSidebarCardMark.detail": "Darstellung einer Karte mit mehreren geteilten Chats in der linken Seitenleiste: farbcodierte Split-Minimap (Standard) oder Split-Badge in der Ecke des aktiven Agents.",
    "settings.experimental.leftSidebarCardMark.minimap": "Split-Minimap (Standard)",
    "settings.experimental.leftSidebarCardMark.badge": "Badge",
    "puppytwo.sidebar.showMoreCount": "{count} weitere",
    "puppytwo.sidebar.computers": "Computer",
    "puppytwo.sidebar.showLess": "Weniger",
    "puppytwo.sidebar.statusRunning": "Läuft",
    "puppytwo.sidebar.statusWaiting": "Freigabe nötig",
    "puppytwo.sidebar.statusFailed": "Fehlgeschlagen"
  }
}"#;

const ADE_NEW_MACHINE_MESSAGES: &str = r#"{
  "en": {
    "ade.newMachine.title": "New cloud machine",
    "ade.newMachine.alreadyYours": "{name} · already yours",
    "ade.newMachine.for": "For",
    "ade.newMachine.justMe": "Private (Just me)",
    "ade.newMachine.justMeDetail": "Only you. Keeps working while your Mac sleeps.",
    "ade.newMachine.teamTitle": "Team computer",
    "ade.newMachine.teamPrivateDetail": "Private to you until you invite people in.",
    "ade.newMachine.teamSharedOneDetail": "Shared with you and 1 invited person.",
    "ade.newMachine.teamSharedManyDetail": "Shared with you and {count} invited people.",
    "ade.newMachine.inviteHeading": "Invite people to this computer",
    "ade.newMachine.invitePlaceholder": "Invite by email…",
    "ade.newMachine.inviteAdd": "Add",
    "ade.newMachine.noTeammatesYet": "No other teammates yet — invite by email below or share anytime later.",
    "ade.newMachine.bootTeamPrivate": "Team computer · Private to you",
    "ade.newMachine.bootTeamShared": "Team computer · Shared with {count}",
    "ade.newMachine.teamDetail": "Everyone in {team}, and their Agents.",
    "ade.newMachine.withScreen": "With a screen",
    "ade.newMachine.withScreenDetail": "See its desktop; Agents can use apps. Starts slower.",
    "ade.newMachine.note": "New chats start on {name} once it is on.",
    "ade.newMachine.cancel": "Cancel",
    "ade.newMachine.turnOn": "Turn on {name}",
    "ade.newMachine.turningOn": "Turning on {name}…",
    "ade.newMachine.creatingBadge": "Creating…",
    "ade.newMachine.justForYou": "Just for you",
    "ade.newMachine.forTeam": "For {team}",
    "ade.newMachine.withScreenSuffix": "with a screen",
    "ade.newMachine.step.getting": "Getting a machine",
    "ade.newMachine.step.workspace": "Setting up the workspace",
    "ade.newMachine.step.connecting": "Connecting",
    "ade.newMachine.bootNote": "The first time takes a little longer. You can keep working; {name} turns on by itself.",
    "ade.newMachine.keepWorking": "Keep working",
    "ade.newMachine.retry": "Retry",
    "ade.newMachine.noSpaceAvailable": "No cloud space is available for creating a new machine.",
    "ade.newMachine.detail.creatingRecord": "Creating cloud machine record…",
    "ade.newMachine.detail.configuringAccess": "Configuring team access…",
    "ade.newMachine.detail.queueing": "Queueing cloud machine…",
    "ade.newMachine.detail.provisioningVm": "Allocating VM & booting system image…",
    "ade.newMachine.detail.startingServices": "VM booted, opening control channel…",
    "ade.newMachine.detail.initializingWorkspace": "Initializing workspace & files…",
    "ade.newMachine.detail.verifyingConnection": "Verifying live filesystem & connecting…"
  },
  "zh-Hans": {
    "ade.newMachine.title": "新建云端电脑",
    "ade.newMachine.alreadyYours": "{name} · 已有同款",
    "ade.newMachine.for": "给谁用",
    "ade.newMachine.justMe": "私人电脑（仅自己）",
    "ade.newMachine.justMeDetail": "只有你能用，Mac 休眠时也会继续运行。",
    "ade.newMachine.teamTitle": "团队协同电脑",
    "ade.newMachine.teamPrivateDetail": "默认仅你可见，选中的成员才能一起使用这台电脑。",
    "ade.newMachine.teamSharedOneDetail": "仅你和 1 位受邀成员可使用这台电脑。",
    "ade.newMachine.teamSharedManyDetail": "仅你和 {count} 位受邀成员可使用这台电脑。",
    "ade.newMachine.inviteHeading": "拉人一起用这台电脑",
    "ade.newMachine.invitePlaceholder": "输入邮箱邀请加入…",
    "ade.newMachine.inviteAdd": "添加",
    "ade.newMachine.noTeammatesYet": "暂无其他成员，可在下方输入邮箱邀请，或建好后随时分享拉人。",
    "ade.newMachine.bootTeamPrivate": "团队电脑 · 仅你可见",
    "ade.newMachine.bootTeamShared": "团队电脑 · 已邀请 {count} 人",
    "ade.newMachine.teamDetail": "{team} 里的每个人和他们的 Agent 都能用。",
    "ade.newMachine.withScreen": "带一块屏幕",
    "ade.newMachine.withScreenDetail": "可在右侧查看桌面，Agent 能操作浏览器和桌面 App；开机稍慢。",
    "ade.newMachine.note": "开好后，新对话就会在 {name} 上开始。",
    "ade.newMachine.cancel": "取消",
    "ade.newMachine.turnOn": "开启 {name}",
    "ade.newMachine.turningOn": "正在开启 {name}…",
    "ade.newMachine.creatingBadge": "新建中",
    "ade.newMachine.justForYou": "仅自己使用",
    "ade.newMachine.forTeam": "属于 {team}",
    "ade.newMachine.withScreenSuffix": "带屏幕",
    "ade.newMachine.step.getting": "领到电脑",
    "ade.newMachine.step.workspace": "准备工作区",
    "ade.newMachine.step.connecting": "连上电脑",
    "ade.newMachine.bootNote": "首次开机稍慢一点。你可以先继续干活，{name} 会在后台自己开好。",
    "ade.newMachine.keepWorking": "先继续干活",
    "ade.newMachine.retry": "重试",
    "ade.newMachine.noSpaceAvailable": "当前没有可用于新建云端电脑的云端空间。",
    "ade.newMachine.detail.creatingRecord": "正在创建云端记录…",
    "ade.newMachine.detail.configuringAccess": "正在配置团队权限…",
    "ade.newMachine.detail.queueing": "正在排队分配云端实例…",
    "ade.newMachine.detail.provisioningVm": "正在分配云端虚拟机并启动系统镜像…",
    "ade.newMachine.detail.startingServices": "虚拟机已启动，正在建立控制通道…",
    "ade.newMachine.detail.initializingWorkspace": "正在初始化工作区与目录…",
    "ade.newMachine.detail.verifyingConnection": "正在校验文件系统并建立连接…"
  },
  "ja": {
    "ade.newMachine.title": "新しいクラウドマシン",
    "ade.newMachine.alreadyYours": "{name} · 使用中",
    "ade.newMachine.for": "利用対象",
    "ade.newMachine.justMe": "自分だけ",
    "ade.newMachine.justMeDetail": "あなた専用。Mac がスリープしても動き続けます。",
    "ade.newMachine.teamDetail": "{team} のメンバー全員と Agent が使えます。",
    "ade.newMachine.withScreen": "画面あり",
    "ade.newMachine.withScreenDetail": "デスクトップを表示し、Agent がアプリを操作できます。起動に少し時間がかかります。",
    "ade.newMachine.note": "起動後、新しいチャットは {name} で始まります。",
    "ade.newMachine.cancel": "キャンセル",
    "ade.newMachine.turnOn": "{name} を起動",
    "ade.newMachine.turningOn": "{name} を起動中…",
    "ade.newMachine.creatingBadge": "作成中…",
    "ade.newMachine.justForYou": "自分専用",
    "ade.newMachine.forTeam": "{team} 用",
    "ade.newMachine.withScreenSuffix": "画面あり",
    "ade.newMachine.step.getting": "マシンを確保中",
    "ade.newMachine.step.workspace": "ワークスペースを準備中",
    "ade.newMachine.step.connecting": "接続中",
    "ade.newMachine.bootNote": "初回起動には少し時間がかかります。作業を続けても {name} は自動で起動します。",
    "ade.newMachine.keepWorking": "作業を続ける",
    "ade.newMachine.retry": "再試行",
    "ade.newMachine.noSpaceAvailable": "新しいマシンを作成できるクラウドスペースがありません。",
    "ade.newMachine.detail.creatingRecord": "クラウドマシンのレコードを作成中…",
    "ade.newMachine.detail.configuringAccess": "チーム権限を設定中…",
    "ade.newMachine.detail.queueing": "クラウドマシンの割り当てを待機中…",
    "ade.newMachine.detail.provisioningVm": "VM を割り当ててシステムイメージを起動中…",
    "ade.newMachine.detail.startingServices": "VM 起動完了、制御チャネルを接続中…",
    "ade.newMachine.detail.initializingWorkspace": "ワークスペースとファイルを初期化中…",
    "ade.newMachine.detail.verifyingConnection": "ファイルシステムを確認して接続中…"
  },
  "ko": {
    "ade.newMachine.title": "새 클라우드 머신",
    "ade.newMachine.alreadyYours": "{name} · 이미 사용 중",
    "ade.newMachine.for": "사용 대상",
    "ade.newMachine.justMe": "나만 사용",
    "ade.newMachine.justMeDetail": "본인 전용입니다. Mac이 잠자도 계속 작업합니다.",
    "ade.newMachine.teamDetail": "{team}의 모든 구성원과 Agent가 사용할 수 있습니다.",
    "ade.newMachine.withScreen": "화면 포함",
    "ade.newMachine.withScreenDetail": "데스크톱을 보고 Agent가 앱을 사용할 수 있습니다. 시작이 다소 느립니다.",
    "ade.newMachine.note": "켜지면 새 대화가 {name}에서 시작됩니다.",
    "ade.newMachine.cancel": "취소",
    "ade.newMachine.turnOn": "{name} 켜기",
    "ade.newMachine.turningOn": "{name} 켜는 중…",
    "ade.newMachine.creatingBadge": "생성 중…",
    "ade.newMachine.justForYou": "나만 사용",
    "ade.newMachine.forTeam": "{team} 전용",
    "ade.newMachine.withScreenSuffix": "화면 포함",
    "ade.newMachine.step.getting": "머신 준비 중",
    "ade.newMachine.step.workspace": "워크스페이스 설정 중",
    "ade.newMachine.step.connecting": "연결 중",
    "ade.newMachine.bootNote": "처음에는 조금 더 걸립니다. 계속 작업하시면 {name}이(가) 알아서 켜집니다.",
    "ade.newMachine.keepWorking": "계속 작업하기",
    "ade.newMachine.retry": "다시 시도",
    "ade.newMachine.noSpaceAvailable": "새 머신을 만들 수 있는 클라우드 스페이스가 없습니다.",
    "ade.newMachine.detail.creatingRecord": "클라우드 머신 레코드 생성 중…",
    "ade.newMachine.detail.configuringAccess": "팀 접근 권한 설정 중…",
    "ade.newMachine.detail.queueing": "클라우드 머신 할당 대기 중…",
    "ade.newMachine.detail.provisioningVm": "VM 할당 및 시스템 이미지 부팅 중…",
    "ade.newMachine.detail.startingServices": "VM 부팅 완료, 제어 채널 여는 중…",
    "ade.newMachine.detail.initializingWorkspace": "워크스페이스 및 파일 초기화 중…",
    "ade.newMachine.detail.verifyingConnection": "파일시스템 확인 및 연결 중…"
  },
  "es": {
    "ade.newMachine.title": "Nueva máquina en la nube",
    "ade.newMachine.alreadyYours": "{name} · ya es tuya",
    "ade.newMachine.for": "Para",
    "ade.newMachine.justMe": "Solo yo",
    "ade.newMachine.justMeDetail": "Solo tú. Sigue trabajando mientras tu Mac duerme.",
    "ade.newMachine.teamDetail": "Todos en {team} y sus Agents.",
    "ade.newMachine.withScreen": "Con pantalla",
    "ade.newMachine.withScreenDetail": "Ve su escritorio; los Agents pueden usar apps. Tarda más en arrancar.",
    "ade.newMachine.note": "Los nuevos chats empezarán en {name} cuando esté encendida.",
    "ade.newMachine.cancel": "Cancelar",
    "ade.newMachine.turnOn": "Encender {name}",
    "ade.newMachine.turningOn": "Encendiendo {name}…",
    "ade.newMachine.creatingBadge": "Creando…",
    "ade.newMachine.justForYou": "Solo para ti",
    "ade.newMachine.forTeam": "Para {team}",
    "ade.newMachine.withScreenSuffix": "con pantalla",
    "ade.newMachine.step.getting": "Obteniendo máquina",
    "ade.newMachine.step.workspace": "Preparando el espacio de trabajo",
    "ade.newMachine.step.connecting": "Conectando",
    "ade.newMachine.bootNote": "La primera vez tarda un poco más. Puedes seguir trabajando; {name} se encenderá sola.",
    "ade.newMachine.keepWorking": "Seguir trabajando",
    "ade.newMachine.retry": "Reintentar",
    "ade.newMachine.noSpaceAvailable": "No hay ningún espacio en la nube disponible para crear una máquina.",
    "ade.newMachine.detail.creatingRecord": "Creando registro de la máquina en la nube…",
    "ade.newMachine.detail.configuringAccess": "Configurando acceso del equipo…",
    "ade.newMachine.detail.queueing": "Encolando máquina en la nube…",
    "ade.newMachine.detail.provisioningVm": "Asignando VM e iniciando imagen del sistema…",
    "ade.newMachine.detail.startingServices": "VM iniciada, abriendo canal de control…",
    "ade.newMachine.detail.initializingWorkspace": "Inicializando espacio de trabajo y archivos…",
    "ade.newMachine.detail.verifyingConnection": "Verificando sistema de archivos y conectando…"
  },
  "pt-BR": {
    "ade.newMachine.title": "Nova máquina na nuvem",
    "ade.newMachine.alreadyYours": "{name} · já é sua",
    "ade.newMachine.for": "Para",
    "ade.newMachine.justMe": "Só eu",
    "ade.newMachine.justMeDetail": "Só você. Continua trabalhando enquanto seu Mac dorme.",
    "ade.newMachine.teamDetail": "Todos em {team} e seus Agents.",
    "ade.newMachine.withScreen": "Com tela",
    "ade.newMachine.withScreenDetail": "Veja a área de trabalho; os Agents podem usar apps. Inicia mais devagar.",
    "ade.newMachine.note": "Novos chats começarão em {name} assim que ligar.",
    "ade.newMachine.cancel": "Cancelar",
    "ade.newMachine.turnOn": "Ligar {name}",
    "ade.newMachine.turningOn": "Ligando {name}…",
    "ade.newMachine.creatingBadge": "Criando…",
    "ade.newMachine.justForYou": "Só para você",
    "ade.newMachine.forTeam": "Para {team}",
    "ade.newMachine.withScreenSuffix": "com tela",
    "ade.newMachine.step.getting": "Obtendo uma máquina",
    "ade.newMachine.step.workspace": "Configurando o espaço de trabalho",
    "ade.newMachine.step.connecting": "Conectando",
    "ade.newMachine.bootNote": "A primeira vez leva um pouco mais. Você pode continuar trabalhando; {name} liga sozinha.",
    "ade.newMachine.keepWorking": "Continuar trabalhando",
    "ade.newMachine.retry": "Tentar novamente",
    "ade.newMachine.noSpaceAvailable": "Nenhum espaço na nuvem está disponível para criar uma nova máquina.",
    "ade.newMachine.detail.creatingRecord": "Criando registro da máquina na nuvem…",
    "ade.newMachine.detail.configuringAccess": "Configurando acesso da equipe…",
    "ade.newMachine.detail.queueing": "Enfileirando máquina na nuvem…",
    "ade.newMachine.detail.provisioningVm": "Alocando VM e iniciando imagem do sistema…",
    "ade.newMachine.detail.startingServices": "VM iniciada, abrindo canal de controle…",
    "ade.newMachine.detail.initializingWorkspace": "Inicializando espaço de trabalho e arquivos…",
    "ade.newMachine.detail.verifyingConnection": "Verificando sistema de arquivos e conectando…"
  },
  "fr": {
    "ade.newMachine.title": "Nouvelle machine cloud",
    "ade.newMachine.alreadyYours": "{name} · déjà la vôtre",
    "ade.newMachine.for": "Pour",
    "ade.newMachine.justMe": "Moi uniquement",
    "ade.newMachine.justMeDetail": "Vous seul. Elle continue de travailler pendant que votre Mac veille.",
    "ade.newMachine.teamDetail": "Tout le monde dans {team}, et leurs Agents.",
    "ade.newMachine.withScreen": "Avec un écran",
    "ade.newMachine.withScreenDetail": "Affichez son bureau ; les Agents peuvent utiliser des apps. Démarre plus lentement.",
    "ade.newMachine.note": "Les nouvelles discussions démarreront sur {name} dès son allumage.",
    "ade.newMachine.cancel": "Annuler",
    "ade.newMachine.turnOn": "Allumer {name}",
    "ade.newMachine.turningOn": "Allumage de {name}…",
    "ade.newMachine.creatingBadge": "Création…",
    "ade.newMachine.justForYou": "Rien que pour vous",
    "ade.newMachine.forTeam": "Pour {team}",
    "ade.newMachine.withScreenSuffix": "avec un écran",
    "ade.newMachine.step.getting": "Attribution d’une machine",
    "ade.newMachine.step.workspace": "Configuration de l’espace de travail",
    "ade.newMachine.step.connecting": "Connexion",
    "ade.newMachine.bootNote": "La première fois prend un peu plus de temps. Vous pouvez continuer ; {name} s’allume toute seule.",
    "ade.newMachine.keepWorking": "Continuer à travailler",
    "ade.newMachine.retry": "Réessayer",
    "ade.newMachine.noSpaceAvailable": "Aucun espace cloud disponible pour créer une nouvelle machine.",
    "ade.newMachine.detail.creatingRecord": "Création de l’enregistrement cloud…",
    "ade.newMachine.detail.configuringAccess": "Configuration de l’accès équipe…",
    "ade.newMachine.detail.queueing": "Mise en file d’attente de la machine…",
    "ade.newMachine.detail.provisioningVm": "Allocation de la VM et démarrage de l’image…",
    "ade.newMachine.detail.startingServices": "VM démarrée, ouverture du canal de contrôle…",
    "ade.newMachine.detail.initializingWorkspace": "Initialisation de l’espace de travail…",
    "ade.newMachine.detail.verifyingConnection": "Vérification des fichiers et connexion…"
  },
  "de": {
    "ade.newMachine.title": "Neuer Cloud-Computer",
    "ade.newMachine.alreadyYours": "{name} · bereits vorhanden",
    "ade.newMachine.for": "Für",
    "ade.newMachine.justMe": "Nur für mich",
    "ade.newMachine.justMeDetail": "Nur du. Arbeitet weiter, während dein Mac im Ruhezustand ist.",
    "ade.newMachine.teamDetail": "Alle in {team} und ihre Agents.",
    "ade.newMachine.withScreen": "Mit Bildschirm",
    "ade.newMachine.withScreenDetail": "Desktop ansehen; Agents können Apps nutzen. Startet etwas langsamer.",
    "ade.newMachine.note": "Neue Chats starten auf {name}, sobald er läuft.",
    "ade.newMachine.cancel": "Abbrechen",
    "ade.newMachine.turnOn": "{name} einschalten",
    "ade.newMachine.turningOn": "{name} wird eingeschaltet…",
    "ade.newMachine.creatingBadge": "Wird erstellt…",
    "ade.newMachine.justForYou": "Nur für dich",
    "ade.newMachine.forTeam": "Für {team}",
    "ade.newMachine.withScreenSuffix": "mit Bildschirm",
    "ade.newMachine.step.getting": "Computer wird bereitgestellt",
    "ade.newMachine.step.workspace": "Arbeitsbereich wird eingerichtet",
    "ade.newMachine.step.connecting": "Verbindung wird hergestellt",
    "ade.newMachine.bootNote": "Beim ersten Mal dauert es etwas länger. Du kannst weiterarbeiten; {name} schaltet sich von selbst ein.",
    "ade.newMachine.keepWorking": "Weiterarbeiten",
    "ade.newMachine.retry": "Erneut versuchen",
    "ade.newMachine.noSpaceAvailable": "Kein Cloud-Space zum Erstellen eines neuen Computers verfügbar.",
    "ade.newMachine.detail.creatingRecord": "Cloud-Computer-Eintrag wird erstellt…",
    "ade.newMachine.detail.configuringAccess": "Teamzugriff wird eingerichtet…",
    "ade.newMachine.detail.queueing": "Cloud-Computer wird eingereiht…",
    "ade.newMachine.detail.provisioningVm": "VM wird zugewiesen & Systemimage gestartet…",
    "ade.newMachine.detail.startingServices": "VM gestartet, Steuerkanal wird geöffnet…",
    "ade.newMachine.detail.initializingWorkspace": "Arbeitsbereich & Dateien werden initialisiert…",
    "ade.newMachine.detail.verifyingConnection": "Dateisystem wird geprüft & verbunden…"
  }
}"#;

const CROSS_PLATFORM_MESSAGES: &str = r#"{
  "en": {
    "native.desktop.showInExplorer": "Show in Explorer",
    "native.desktop.showInFiles": "Show in Files",
    "native.credentials.unavailable": "System credential storage is not available. Install or start a desktop keyring service (for example GNOME Keyring or KWallet) and try again.",
    "native.credentials.locked": "System credential storage is locked. Unlock your desktop keyring and try again.",
    "native.web.embeddedUnavailable": "Embedded web preview is not available on this platform.",
    "native.web.openInBrowser": "Open in browser",
    "native.web.openExternally": "Open with default app",
    "native.web.viewSource": "View source",
    "native.window.minimize": "Minimize",
    "native.window.maximize": "Maximize",
    "native.window.restore": "Restore",
    "native.window.close": "Close",
    "native.window.menu": "Menu"
  },
  "zh-Hans": {
    "native.desktop.showInExplorer": "在资源管理器中显示",
    "native.desktop.showInFiles": "在文件管理器中显示",
    "native.credentials.unavailable": "系统凭据存储不可用。请安装或启动桌面密钥环服务（如 GNOME Keyring 或 KWallet）后重试。",
    "native.credentials.locked": "系统凭据存储已锁定。请先解锁桌面密钥环后重试。",
    "native.web.embeddedUnavailable": "当前平台暂不支持内嵌网页预览。",
    "native.web.openInBrowser": "在浏览器中打开",
    "native.web.openExternally": "使用默认应用打开",
    "native.web.viewSource": "查看源码",
    "native.window.minimize": "最小化",
    "native.window.maximize": "最大化",
    "native.window.restore": "还原",
    "native.window.close": "关闭",
    "native.window.menu": "菜单"
  },
  "ja": {
    "native.desktop.showInExplorer": "エクスプローラーで表示",
    "native.desktop.showInFiles": "ファイルマネージャーで表示",
    "native.credentials.unavailable": "システムの資格情報ストレージを利用できません。デスクトップのキーリングサービスを起動してから再試行してください。",
    "native.credentials.locked": "システムの資格情報ストレージがロックされています。ロックを解除してから再試行してください。",
    "native.web.embeddedUnavailable": "このプラットフォームでは組み込み Web プレビューを利用できません。",
    "native.web.openInBrowser": "ブラウザーで開く",
    "native.web.openExternally": "既定のアプリで開く",
    "native.web.viewSource": "ソースを表示",
    "native.window.minimize": "最小化",
    "native.window.maximize": "最大化",
    "native.window.restore": "元に戻す",
    "native.window.close": "閉じる",
    "native.window.menu": "メニュー"
  },
  "ko": {
    "native.desktop.showInExplorer": "탐색기에서 표시",
    "native.desktop.showInFiles": "파일 관리자에서 표시",
    "native.credentials.unavailable": "시스템 자격 증명 저장소를 사용할 수 없습니다. 데스크톱 키링 서비스를 설치하거나 시작한 후 다시 시도하세요.",
    "native.credentials.locked": "시스템 자격 증명 저장소가 잠겨 있습니다. 데스크톱 키링의 잠금을 해제한 후 다시 시도하세요.",
    "native.web.embeddedUnavailable": "이 플랫폼에서는 내장 웹 미리 보기를 사용할 수 없습니다.",
    "native.web.openInBrowser": "브라우저에서 열기",
    "native.web.openExternally": "기본 앱으로 열기",
    "native.web.viewSource": "소스 보기",
    "native.window.minimize": "최소화",
    "native.window.maximize": "최대화",
    "native.window.restore": "복원",
    "native.window.close": "닫기",
    "native.window.menu": "메뉴"
  },
  "es": {
    "native.desktop.showInExplorer": "Mostrar en el Explorador",
    "native.desktop.showInFiles": "Mostrar en Archivos",
    "native.credentials.unavailable": "El almacenamiento de credenciales del sistema no está disponible. Inicia un servicio de llavero de escritorio e inténtalo de nuevo.",
    "native.credentials.locked": "El almacenamiento de credenciales del sistema está bloqueado. Desbloquea tu llavero de escritorio e inténtalo de nuevo.",
    "native.web.embeddedUnavailable": "La vista previa web integrada no está disponible en esta plataforma.",
    "native.web.openInBrowser": "Abrir en el navegador",
    "native.web.openExternally": "Abrir con la aplicación predeterminada",
    "native.web.viewSource": "Ver código fuente",
    "native.window.minimize": "Minimizar",
    "native.window.maximize": "Maximizar",
    "native.window.restore": "Restaurar",
    "native.window.close": "Cerrar",
    "native.window.menu": "Menú"
  },
  "pt-BR": {
    "native.desktop.showInExplorer": "Mostrar no Explorador",
    "native.desktop.showInFiles": "Mostrar em Arquivos",
    "native.credentials.unavailable": "O armazenamento de credenciais do sistema não está disponível. Inicie um serviço de chaveiro da área de trabalho e tente novamente.",
    "native.credentials.locked": "O armazenamento de credenciais do sistema está bloqueado. Desbloqueie seu chaveiro e tente novamente.",
    "native.web.embeddedUnavailable": "A visualização da web incorporada não está disponível nesta plataforma.",
    "native.web.openInBrowser": "Abrir no navegador",
    "native.web.openExternally": "Abrir com o aplicativo padrão",
    "native.web.viewSource": "Ver código-fonte",
    "native.window.minimize": "Minimizar",
    "native.window.maximize": "Maximizar",
    "native.window.restore": "Restaurar",
    "native.window.close": "Fechar",
    "native.window.menu": "Menu"
  },
  "fr": {
    "native.desktop.showInExplorer": "Afficher dans l’Explorateur",
    "native.desktop.showInFiles": "Afficher dans Fichiers",
    "native.credentials.unavailable": "Le stockage d’identifiants système n’est pas disponible. Démarrez un service de trousseau de bureau et réessayez.",
    "native.credentials.locked": "Le stockage d’identifiants système est verrouillé. Déverrouillez votre trousseau et réessayez.",
    "native.web.embeddedUnavailable": "L’aperçu web intégré n’est pas disponible sur cette plateforme.",
    "native.web.openInBrowser": "Ouvrir dans le navigateur",
    "native.web.openExternally": "Ouvrir avec l’application par défaut",
    "native.web.viewSource": "Voir le code source",
    "native.window.minimize": "Réduire",
    "native.window.maximize": "Agrandir",
    "native.window.restore": "Restaurer",
    "native.window.close": "Fermer",
    "native.window.menu": "Menu"
  },
  "de": {
    "native.desktop.showInExplorer": "Im Explorer anzeigen",
    "native.desktop.showInFiles": "In Dateien anzeigen",
    "native.credentials.unavailable": "Der System-Anmeldeinformationsspeicher ist nicht verfügbar. Starten Sie einen Desktop-Schlüsselbunddienst und versuchen Sie es erneut.",
    "native.credentials.locked": "Der System-Anmeldeinformationsspeicher ist gesperrt. Entsperren Sie Ihren Schlüsselbund und versuchen Sie es erneut.",
    "native.web.embeddedUnavailable": "Die eingebettete Webvorschau ist auf dieser Plattform nicht verfügbar.",
    "native.web.openInBrowser": "Im Browser öffnen",
    "native.web.openExternally": "Mit Standard-App öffnen",
    "native.web.viewSource": "Quelltext anzeigen",
    "native.window.minimize": "Minimieren",
    "native.window.maximize": "Maximieren",
    "native.window.restore": "Wiederherstellen",
    "native.window.close": "Schließen",
    "native.window.menu": "Menü"
  }
}"#;

const DOCUMENT_RECONCILE_MESSAGES: &str = r#"{
  "en": {
    "native.editor.updatedFromDiskUndo": "Updated from disk — press ⌘Z to undo",
    "native.editor.undo": "Undo",
    "native.editor.conflictCompare": "Compare",
    "native.editor.conflictKeepMine": "Keep Mine",
    "native.editor.conflictAcceptRemote": "Accept Remote",
    "native.editor.conflictSaveCopy": "Save As Copy",
    "native.editor.conflictTitle": "Cloud Conflict Comparison",
    "native.editor.conflictMessage": "The Cloud file changed in overlapping sections. Choose how to resolve:",
    "native.editor.conflictMineHeader": "My Draft (Unsaved)",
    "native.editor.conflictRemoteHeader": "Remote Version (Cloud)",
    "native.editor.lineEndingsReadOnly": "Opened read-only because this file contains mixed or CR-only line endings.",
    "native.editor.normalizeLineEndingsAndEdit": "Normalize line endings and edit",
    "native.editor.draftRecovered": "Recovered unsaved draft from local journal",
    "native.editor.saveStaleLease": "Workspace access expired before saving. Reopen the project to continue.",
    "native.editor.saveOutcomeUnknown": "Workspace state changed while saving; verify the file before retrying.",
    "native.editor.saveTargetMissing": "The file no longer exists at its path. Your draft is preserved locally."
  },
  "zh-Hans": {
    "native.editor.updatedFromDiskUndo": "已从磁盘更新 — 按 ⌘Z 可撤销",
    "native.editor.undo": "撤销",
    "native.editor.conflictCompare": "比较",
    "native.editor.conflictKeepMine": "保留我的",
    "native.editor.conflictAcceptRemote": "采纳远端",
    "native.editor.conflictSaveCopy": "另存为副本",
    "native.editor.conflictTitle": "云端冲突对比",
    "native.editor.conflictMessage": "云端文件在重叠区段发生了变化，请选择处理方式：",
    "native.editor.conflictMineHeader": "我的草稿（未保存）",
    "native.editor.conflictRemoteHeader": "远端版本（云端）",
    "native.editor.lineEndingsReadOnly": "此文件包含混合换行或仅 CR 换行，已按只读方式打开。",
    "native.editor.normalizeLineEndingsAndEdit": "统一换行后编辑",
    "native.editor.draftRecovered": "已从本地草稿日志恢复未保存的草稿",
    "native.editor.saveStaleLease": "工作区授权在保存前已过期，请重新打开项目后继续。",
    "native.editor.saveOutcomeUnknown": "保存期间工作区状态发生变化，请核对文件后再重试。",
    "native.editor.saveTargetMissing": "原路径下的文件已不存在，你的草稿已在本地保留。"
  },
  "ja": {
    "native.editor.updatedFromDiskUndo": "ディスクから更新されました — ⌘Z で元に戻せます",
    "native.editor.undo": "元に戻す",
    "native.editor.conflictCompare": "比較",
    "native.editor.conflictKeepMine": "自分の変更を保持",
    "native.editor.conflictAcceptRemote": "リモートを採用",
    "native.editor.conflictSaveCopy": "コピーとして保存",
    "native.editor.conflictTitle": "クラウド競合の比較",
    "native.editor.conflictMessage": "クラウド上のファイルが重複する箇所で変更されました。解決方法を選択してください：",
    "native.editor.conflictMineHeader": "自分の下書き（未保存）",
    "native.editor.conflictRemoteHeader": "リモート版（クラウド）",
    "native.editor.lineEndingsReadOnly": "混在または CR のみの改行が含まれているため、読み取り専用で開いています。",
    "native.editor.normalizeLineEndingsAndEdit": "改行コードを統一して編集",
    "native.editor.draftRecovered": "ローカルジャーナルから未保存の下書きを復元しました",
    "native.editor.saveStaleLease": "保存前にワークスペースの権限が失効しました。プロジェクトを開き直してください。",
    "native.editor.saveOutcomeUnknown": "保存中にワークスペースの状態が変化しました。再試行する前にファイルを確認してください。",
    "native.editor.saveTargetMissing": "元のパスにファイルが存在しません。下書きはローカルに保持されています。"
  },
  "ko": {
    "native.editor.updatedFromDiskUndo": "디스크에서 업데이트됨 — 실행 취소하려면 ⌘Z를 누르세요",
    "native.editor.undo": "실행 취소",
    "native.editor.conflictCompare": "비교",
    "native.editor.conflictKeepMine": "내 변경 유지",
    "native.editor.conflictAcceptRemote": "원격 적용",
    "native.editor.conflictSaveCopy": "사본으로 저장",
    "native.editor.conflictTitle": "클라우드 충돌 비교",
    "native.editor.conflictMessage": "클라우드 파일의 겹치는 구간이 변경되었습니다. 해결 방법을 선택하세요:",
    "native.editor.conflictMineHeader": "내 초안(저장 안 됨)",
    "native.editor.conflictRemoteHeader": "원격 버전(클라우드)",
    "native.editor.lineEndingsReadOnly": "혼합 또는 CR 전용 줄바꿈이 포함되어 읽기 전용으로 열렸습니다.",
    "native.editor.normalizeLineEndingsAndEdit": "줄바꿈 통일 후 편집",
    "native.editor.draftRecovered": "로컬 저널에서 저장되지 않은 초안을 복구했습니다",
    "native.editor.saveStaleLease": "저장 전에 작업 공간 권한이 만료되었습니다. 프로젝트를 다시 열어 계속하세요.",
    "native.editor.saveOutcomeUnknown": "저장 중 작업 공간 상태가 변경되었습니다. 다시 시도하기 전에 파일을 확인하세요.",
    "native.editor.saveTargetMissing": "경로에 파일이 더 이상 존재하지 않습니다. 초안은 로컬에 보존되어 있습니다."
  },
  "es": {
    "native.editor.updatedFromDiskUndo": "Actualizado desde el disco — pulsa ⌘Z para deshacer",
    "native.editor.undo": "Deshacer",
    "native.editor.conflictCompare": "Comparar",
    "native.editor.conflictKeepMine": "Conservar lo mío",
    "native.editor.conflictAcceptRemote": "Aceptar remoto",
    "native.editor.conflictSaveCopy": "Guardar como copia",
    "native.editor.conflictTitle": "Comparación de conflicto en la nube",
    "native.editor.conflictMessage": "El archivo en la nube cambió en secciones superpuestas. Elige cómo resolverlo:",
    "native.editor.conflictMineHeader": "Mi borrador (sin guardar)",
    "native.editor.conflictRemoteHeader": "Versión remota (nube)",
    "native.editor.lineEndingsReadOnly": "Abierto en solo lectura porque este archivo contiene saltos de línea mixtos o solo CR.",
    "native.editor.normalizeLineEndingsAndEdit": "Normalizar saltos de línea y editar",
    "native.editor.draftRecovered": "Se recuperó el borrador sin guardar del registro local",
    "native.editor.saveStaleLease": "El acceso al espacio de trabajo caducó antes de guardar. Vuelve a abrir el proyecto.",
    "native.editor.saveOutcomeUnknown": "El estado del espacio de trabajo cambió al guardar; verifica el archivo antes de reintentar.",
    "native.editor.saveTargetMissing": "El archivo ya no existe en su ruta. Tu borrador se conserva localmente."
  },
  "pt-BR": {
    "native.editor.updatedFromDiskUndo": "Atualizado do disco — pressione ⌘Z para desfazer",
    "native.editor.undo": "Desfazer",
    "native.editor.conflictCompare": "Comparar",
    "native.editor.conflictKeepMine": "Manter o meu",
    "native.editor.conflictAcceptRemote": "Aceitar remoto",
    "native.editor.conflictSaveCopy": "Salvar como cópia",
    "native.editor.conflictTitle": "Comparação de conflito na nuvem",
    "native.editor.conflictMessage": "O arquivo na nuvem mudou em trechos sobrepostos. Escolha como resolver:",
    "native.editor.conflictMineHeader": "Meu rascunho (não salvo)",
    "native.editor.conflictRemoteHeader": "Versão remota (nuvem)",
    "native.editor.lineEndingsReadOnly": "Aberto somente leitura porque este arquivo contém quebras de linha mistas ou apenas CR.",
    "native.editor.normalizeLineEndingsAndEdit": "Normalizar quebras de linha e editar",
    "native.editor.draftRecovered": "Rascunho não salvo recuperado do diário local",
    "native.editor.saveStaleLease": "O acesso ao espaço de trabalho expirou antes de salvar. Reabra o projeto para continuar.",
    "native.editor.saveOutcomeUnknown": "O estado do espaço de trabalho mudou durante o salvamento; verifique o arquivo antes de tentar novamente.",
    "native.editor.saveTargetMissing": "O arquivo não existe mais no caminho original. Seu rascunho está preservado localmente."
  },
  "fr": {
    "native.editor.updatedFromDiskUndo": "Mis à jour depuis le disque — appuyez sur ⌘Z pour annuler",
    "native.editor.undo": "Annuler",
    "native.editor.conflictCompare": "Comparer",
    "native.editor.conflictKeepMine": "Garder le mien",
    "native.editor.conflictAcceptRemote": "Accepter le distant",
    "native.editor.conflictSaveCopy": "Enregistrer une copie",
    "native.editor.conflictTitle": "Comparaison du conflit Cloud",
    "native.editor.conflictMessage": "Le fichier Cloud a été modifié sur des sections qui se chevauchent. Choisissez comment résoudre :",
    "native.editor.conflictMineHeader": "Mon brouillon (non enregistré)",
    "native.editor.conflictRemoteHeader": "Version distante (Cloud)",
    "native.editor.lineEndingsReadOnly": "Ouvert en lecture seule car ce fichier contient des fins de ligne mixtes ou CR seul.",
    "native.editor.normalizeLineEndingsAndEdit": "Normaliser les fins de ligne et modifier",
    "native.editor.draftRecovered": "Brouillon non enregistré récupéré depuis le journal local",
    "native.editor.saveStaleLease": "L’accès à l’espace de travail a expiré avant l’enregistrement. Rouvrez le projet pour continuer.",
    "native.editor.saveOutcomeUnknown": "L’état de l’espace de travail a changé pendant l’enregistrement ; vérifiez le fichier avant de réessayer.",
    "native.editor.saveTargetMissing": "Le fichier n’existe plus à son emplacement. Votre brouillon est conservé localement."
  },
  "de": {
    "native.editor.updatedFromDiskUndo": "Von der Festplatte aktualisiert — ⌘Z zum Rückgängigmachen",
    "native.editor.undo": "Rückgängig",
    "native.editor.conflictCompare": "Vergleichen",
    "native.editor.conflictKeepMine": "Meins behalten",
    "native.editor.conflictAcceptRemote": "Remote übernehmen",
    "native.editor.conflictSaveCopy": "Als Kopie speichern",
    "native.editor.conflictTitle": "Cloud-Konfliktvergleich",
    "native.editor.conflictMessage": "Die Cloud-Datei wurde in überlappenden Abschnitten geändert. Wählen Sie eine Lösung:",
    "native.editor.conflictMineHeader": "Mein Entwurf (ungespeichert)",
    "native.editor.conflictRemoteHeader": "Remote-Version (Cloud)",
    "native.editor.lineEndingsReadOnly": "Schreibgeschützt geöffnet, da diese Datei gemischte oder reine CR-Zeilenenden enthält.",
    "native.editor.normalizeLineEndingsAndEdit": "Zeilenenden vereinheitlichen und bearbeiten",
    "native.editor.draftRecovered": "Ungespeicherter Entwurf aus lokalem Journal wiederhergestellt",
    "native.editor.saveStaleLease": "Der Arbeitsbereichszugriff ist vor dem Speichern abgelaufen. Öffnen Sie das Projekt erneut.",
    "native.editor.saveOutcomeUnknown": "Der Arbeitsbereichsstatus hat sich beim Speichern geändert; prüfen Sie die Datei vor einem erneuten Versuch.",
    "native.editor.saveTargetMissing": "Die Datei existiert nicht mehr am ursprünglichen Pfad. Ihr Entwurf bleibt lokal erhalten."
  }
}"#;

thread_local! {
    static CURRENT: std::cell::RefCell<String> = std::cell::RefCell::new(initial_code());
}
fn initial_code() -> String {
    std::env::var("PUPPYONE_LOCALE")
        .ok()
        .filter(|code| Locale::choices().any(|(id, _)| id == code))
        .unwrap_or_else(|| "en".into())
}
/// The shell publishes the persisted locale here; every view reads it through `t`/`tf`.
pub fn set_current(code: &str) {
    if Locale::choices().any(|(id, _)| id == code) {
        CURRENT.with(|c| *c.borrow_mut() = code.into());
    }
}
/// `resolveSystemLocale`: first OS language with a production catalog, by
/// exact tag, script (`zh-Hans`), region-less language, else English.
pub fn resolve_system(languages: &[String]) -> &'static str {
    let choices: Vec<&'static str> = Locale::choices().map(|(id, _)| id).collect();
    resolve_among(&choices, languages)
}
fn resolve_among<'a>(choices: &[&'a str], languages: &[String]) -> &'a str {
    for tag in languages {
        let tag = tag.replace('_', "-");
        if let Some(found) = choices.iter().find(|c| c.eq_ignore_ascii_case(&tag)) {
            return found;
        }
        let lower = tag.to_lowercase();
        if lower.starts_with("zh") {
            let traditional = ["hant", "tw", "hk", "mo"].iter().any(|t| lower.contains(t));
            let target = if traditional { "zh-Hant" } else { "zh-Hans" };
            if let Some(found) = choices.iter().find(|c| **c == target) {
                return found;
            }
            continue;
        }
        if lower.starts_with("pt")
            && let Some(found) = choices.iter().find(|c| c.starts_with("pt"))
        {
            return found;
        }
        let language = lower.split('-').next().unwrap_or_default();
        if let Some(found) = choices.iter().find(|c| c.to_lowercase() == language) {
            return found;
        }
    }
    "en"
}
/// The manifest's `productionReady` locales: a locale whose release flag
/// is off is neither offered nor chosen for the system.
fn ready(manifest: &Value) -> impl Iterator<Item = (&str, &str)> {
    manifest["locales"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["productionReady"].as_bool() == Some(true))
        .map(|v| (v["locale"].as_str().unwrap(), v["label"].as_str().unwrap()))
}
/// Catalog id the OS language resolves to.
pub fn system_locale() -> &'static str {
    resolve_system(crate::platform::environment::system_languages())
}
/// Resolve a stored preference (`system` or a locale id) to a catalog id.
pub fn resolve_preference(preference: &str, languages: &[String]) -> &'static str {
    Locale::choices()
        .map(|(id, _)| id)
        .find(|id| *id == preference)
        .unwrap_or_else(|| resolve_system(languages))
}
/// The calling thread's locale code (workers inherit it from their spawner).
pub fn current_code() -> String {
    CURRENT.with(|c| c.borrow().clone())
}
pub fn current() -> Locale {
    Locale {
        code: CURRENT.with(|c| c.borrow().clone()),
    }
}
/// `std::thread::spawn` for workers whose errors reach the UI: the worker
/// inherits the spawning thread's locale, since `CURRENT` is per thread.
pub fn spawn<F>(work: F) -> std::thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    // Workers inherit the locale; a panic is recorded and contained so one
    // failing reader cannot take every window down.
    crate::platform::watchdog::spawn_contained("worker", work, |_| {})
}
/// The current locale's messages whose keys start with one of `prefixes`
/// (English where a translation is missing), for bundled product web views.
pub fn messages(prefixes: &[&str]) -> serde_json::Map<String, Value> {
    let locale = current();
    data()["catalogs"]["en"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| prefixes.iter().any(|p| key.starts_with(p)))
        .map(|(key, _)| (key.clone(), Value::String(locale.text(key).to_owned())))
        .collect()
}
/// `bidiIsolate(value)`: an interpolated value isolated from the message's
/// direction (U+2068 … U+2069).
pub fn bidi_isolate(value: &str) -> String {
    if value.starts_with('\u{2068}') && value.ends_with('\u{2069}') {
        return value.to_string();
    }
    format!("\u{2068}{value}\u{2069}")
}

/// How `Intl.NumberFormat` writes numbers in each product language: decimal
/// mark, group separator, the fewest integer digits that are grouped, and
/// where a currency symbol stands. `fixtures/ui/number-format-oracle.json`
/// (`tools/reference-number-format.mjs`, from Intl itself) pins them.
struct NumberStyle {
    decimal: char,
    group: char,
    min_grouped: usize,
    currency: CurrencyPosition,
}
enum CurrencyPosition {
    /// `$20`
    Before,
    /// `$ 20` (no-break space)
    BeforeSpaced,
    /// `20 $` (no-break space)
    After,
}
fn number_style(code: &str) -> NumberStyle {
    let (decimal, group, min_grouped, currency) = match code {
        // Spanish groups only five digits and more.
        "es" => (',', '.', 5, CurrencyPosition::After),
        "pt-BR" => (',', '.', 4, CurrencyPosition::BeforeSpaced),
        // A narrow no-break space.
        "fr" => (',', '\u{202f}', 4, CurrencyPosition::After),
        "de" => (',', '.', 4, CurrencyPosition::After),
        _ => ('.', ',', 4, CurrencyPosition::Before),
    };
    NumberStyle {
        decimal,
        group,
        min_grouped,
        currency,
    }
}
/// `value` at most `max` and at least `min` fraction digits, rounded half
/// away from zero on its shortest decimal form, as Intl's `halfExpand` does.
fn decimal_digits(value: f64, min: usize, max: usize) -> (bool, String, String) {
    let text = format!("{}", value.abs());
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(max)).collect();
    let mut int_len = int.len();
    if frac.as_bytes().get(max).is_some_and(|d| *d >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                int_len += 1;
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let int = String::from_utf8(digits[..int_len].to_vec()).unwrap_or_default();
    let mut frac = String::from_utf8(digits[int_len..].to_vec()).unwrap_or_default();
    while frac.len() > min && frac.ends_with('0') {
        frac.pop();
    }
    while frac.len() < min {
        frac.push('0');
    }
    (value.is_sign_negative(), int, frac)
}
fn grouped(int: &str, style: &NumberStyle) -> String {
    if int.len() < style.min_grouped {
        return int.to_owned();
    }
    let mut out = String::new();
    for (index, digit) in int.chars().enumerate() {
        if index > 0 && (int.len() - index).is_multiple_of(3) {
            out.push(style.group);
        }
        out.push(digit);
    }
    out
}
fn number_in(code: &str, value: f64, min: usize, max: usize) -> (bool, String) {
    let style = number_style(code);
    let (negative, int, frac) = decimal_digits(value, min, max);
    let mut text = grouped(&int, &style);
    if !frac.is_empty() {
        text.push(style.decimal);
        text.push_str(&frac);
    }
    (negative, text)
}
/// `formatNumber(value, {maximumFractionDigits})` in `code`.
pub fn format_decimal_in(code: &str, value: f64, max_fraction: usize) -> String {
    let (negative, text) = number_in(code, value, 0, max_fraction);
    if negative { format!("-{text}") } else { text }
}
/// `formatNumber(value, {style: "percent", maximumFractionDigits: 0})` in
/// `code`: Spanish, French and German set the sign apart with a no-break
/// space.
pub fn format_percent_in(code: &str, value: f64) -> String {
    let (negative, text) = number_in(code, value * 100., 0, 0);
    let sign = if matches!(code, "es" | "fr" | "de") {
        "\u{a0}%"
    } else {
        "%"
    };
    format!("{}{text}{sign}", if negative { "-" } else { "" })
}
/// `format_percent_in` in the current locale.
pub fn format_percent(value: f64) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    format_percent_in(&code, value)
}
/// `formatNumber(value)` (`Intl.NumberFormat`) for an integer in the current
/// locale.
pub fn format_number(value: i64) -> String {
    format_decimal_in(&current_code(), value as f64, 0)
}
/// `formatNumber(value, {maximumFractionDigits})` in the current locale.
pub fn format_decimal(value: f64, max_fraction: usize) -> String {
    format_decimal_in(&current_code(), value, max_fraction)
}
/// `formatNumber(amount, {style: "currency", currencyDisplay: "narrowSymbol",
/// maximumFractionDigits: fraction})` in `code`; the currency's minor digits
/// are shown when `fraction` is 2.
pub fn format_currency_in(code: &str, amount: f64, currency: &str, fraction: usize) -> String {
    let (negative, number) = number_in(code, amount, fraction, fraction);
    let symbol = match currency.to_ascii_uppercase().as_str() {
        "USD" => "$".to_owned(),
        "EUR" => "€".to_owned(),
        "GBP" => "£".to_owned(),
        other => other.to_owned(),
    };
    let sign = if negative { "-" } else { "" };
    match number_style(code).currency {
        CurrencyPosition::Before => format!("{sign}{symbol}{number}"),
        CurrencyPosition::BeforeSpaced => format!("{sign}{symbol}\u{a0}{number}"),
        CurrencyPosition::After => format!("{sign}{number}\u{a0}{symbol}"),
    }
}
/// `format_currency_in` in the current locale.
pub fn format_currency(amount: f64, currency: &str, fraction: usize) -> String {
    format_currency_in(&current_code(), amount, currency, fraction)
}

/// Parameter-free message in the current locale.
pub fn t(key: &str) -> &'static str {
    current().text(key)
}
/// Formatted message in the current locale.
pub fn tf(key: &str, args: &[(&str, Arg)]) -> String {
    current().format(key, args)
}

#[derive(Clone, Debug)]
pub enum Arg {
    Text(String),
    Number(i64),
}
impl From<&str> for Arg {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<String> for Arg {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<usize> for Arg {
    fn from(value: usize) -> Self {
        Self::Number(value as i64)
    }
}
impl From<i64> for Arg {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}
impl From<u32> for Arg {
    fn from(value: u32) -> Self {
        Self::Number(value as i64)
    }
}

#[derive(Clone)]
pub struct Locale {
    pub code: String,
}
impl Default for Locale {
    fn default() -> Self {
        current()
    }
}
impl Locale {
    pub fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
        ready(data())
    }
    pub fn set(&mut self, code: &str) -> bool {
        if Self::choices().any(|(id, _)| id == code) && self.code != code {
            self.code = code.into();
            true
        } else {
            false
        }
    }
    pub fn text(&self, key: &str) -> &'static str {
        data()["catalogs"][&self.code][key]
            .as_str()
            .or_else(|| data()["catalogs"]["en"][key].as_str())
            .or_else(|| native()["catalogs"][&self.code][key].as_str())
            .or_else(|| native()["catalogs"]["en"][key].as_str())
            .unwrap_or_else(|| intern(key))
    }
    pub fn format(&self, key: &str, args: &[(&str, Arg)]) -> String {
        format_message(self.text(key), args, &self.code)
    }
}

/// Missing keys are a projection defect; show the key rather than invent copy.
/// Interned once so repeated renders do not allocate.
fn intern(key: &str) -> &'static str {
    static KEYS: OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> =
        OnceLock::new();
    let mut keys = KEYS.get_or_init(Default::default).lock().unwrap();
    if let Some(found) = keys.get(key) {
        return found;
    }
    let leaked: &'static str = Box::leak(key.to_owned().into_boxed_str());
    keys.insert(leaked);
    leaked
}

fn plural_category(code: &str, n: i64) -> &'static str {
    match code {
        "ja" | "ko" | "zh-Hans" | "zh-Hant" => "other",
        "fr" | "pt-BR" => {
            if n == 0 || n == 1 {
                "one"
            } else {
                "other"
            }
        }
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

/// Render one ICU message. Unknown arguments render as their name so a
/// projection mismatch stays visible.
pub fn format_message(pattern: &str, args: &[(&str, Arg)], code: &str) -> String {
    render(pattern, args, code, None)
}
fn arg<'a>(args: &'a [(&str, Arg)], name: &str) -> Option<&'a Arg> {
    args.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
}
fn render(pattern: &str, args: &[(&str, Arg)], code: &str, hash: Option<i64>) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => {
                let end = matching(&chars, i);
                let body: String = chars[i + 1..end].iter().collect();
                out.push_str(&placeholder(&body, args, code));
                i = end + 1;
            }
            '#' if hash.is_some() => {
                out.push_str(&hash.unwrap().to_string());
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}
fn matching(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    for (j, c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    chars.len() - 1
}
fn placeholder(body: &str, args: &[(&str, Arg)], code: &str) -> String {
    let mut parts = body.splitn(3, ',');
    let name = parts.next().unwrap_or_default().trim();
    let kind = parts.next().map(str::trim);
    let value = arg(args, name);
    match (kind, value) {
        (None, Some(Arg::Text(text))) => text.clone(),
        (None | Some("number"), Some(Arg::Number(n))) => n.to_string(),
        (Some("plural"), Some(Arg::Number(n))) => {
            let options = parts.next().unwrap_or_default();
            let branches = branches(options);
            let exact = format!("={n}");
            let category = plural_category(code, *n);
            branches
                .iter()
                .find(|(k, _)| *k == exact)
                .or_else(|| branches.iter().find(|(k, _)| *k == category))
                .or_else(|| branches.iter().find(|(k, _)| *k == "other"))
                .map(|(_, v)| render(v, args, code, Some(*n)))
                .unwrap_or_default()
        }
        // `{gender, select, female {…} other {…}}`: the exact key, else other.
        (Some("select"), Some(value)) => {
            let key = match value {
                Arg::Text(text) => text.clone(),
                Arg::Number(n) => n.to_string(),
            };
            let branches = branches(parts.next().unwrap_or_default());
            branches
                .iter()
                .find(|(k, _)| *k == key)
                .or_else(|| branches.iter().find(|(k, _)| *k == "other"))
                .map(|(_, v)| render(v, args, code, None))
                .unwrap_or_default()
        }
        (_, Some(Arg::Text(text))) => text.clone(),
        _ => format!("{{{name}}}"),
    }
}
fn branches(options: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = options.chars().collect();
    let mut result = vec![];
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < chars.len() && chars[i] != '{' && !chars[i].is_whitespace() {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect();
        while i < chars.len() && chars[i] != '{' {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let end = matching(&chars, i);
        result.push((key, chars[i + 1..end].iter().collect()));
        i = end + 1;
    }
    result
}

/// A unit of [`relative_past`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    Minute,
    Hour,
    Day,
}
/// `Intl.RelativeTimeFormat(locale, { numeric: "always" }).format(-n, unit)`
/// in the current locale: "2 minutes ago", "2分钟前", "vor 2 Minuten".
pub fn relative_past(n: i64, unit: TimeUnit) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    relative_past_in(&code, n, unit)
}
fn relative_past_in(code: &str, n: i64, unit: TimeUnit) -> String {
    use TimeUnit::*;
    let one = plural_category(code, n) == "one";
    let pick = |singular: &'static str, plural: &'static str| if one { singular } else { plural };
    match code {
        "zh-Hans" => format!(
            "{n}{}前",
            match unit {
                Minute => "分钟",
                Hour => "小时",
                Day => "天",
            }
        ),
        "ja" => format!(
            "{n} {}前",
            match unit {
                Minute => "分",
                Hour => "時間",
                Day => "日",
            }
        ),
        "ko" => format!(
            "{n}{} 전",
            match unit {
                Minute => "분",
                Hour => "시간",
                Day => "일",
            }
        ),
        "de" => format!(
            "vor {n} {}",
            match unit {
                Minute => pick("Minute", "Minuten"),
                Hour => pick("Stunde", "Stunden"),
                Day => pick("Tag", "Tagen"),
            }
        ),
        "fr" => format!(
            "il y a {n} {}",
            match unit {
                Minute => pick("minute", "minutes"),
                Hour => pick("heure", "heures"),
                Day => pick("jour", "jours"),
            }
        ),
        "es" => format!(
            "hace {n} {}",
            match unit {
                Minute => pick("minuto", "minutos"),
                Hour => pick("hora", "horas"),
                Day => pick("día", "días"),
            }
        ),
        "pt-BR" => format!(
            "há {n} {}",
            match unit {
                Minute => pick("minuto", "minutos"),
                Hour => pick("hora", "horas"),
                Day => pick("dia", "dias"),
            }
        ),
        _ => format!(
            "{n} {} ago",
            match unit {
                Minute => pick("minute", "minutes"),
                Hour => pick("hour", "hours"),
                Day => pick("day", "days"),
            }
        ),
    }
}

/// Compact localized past relative time for narrow sidebar metadata lines
/// ("5m ago", "4h ago", "3d ago", "4小时前", "4時間前").
pub fn relative_past_short(n: i64, unit: TimeUnit) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    relative_past_short_in(&code, n, unit)
}
fn relative_past_short_in(code: &str, n: i64, unit: TimeUnit) -> String {
    use TimeUnit::*;
    match code {
        "zh-Hans" => format!(
            "{n}{}前",
            match unit {
                Minute => "分钟",
                Hour => "小时",
                Day => "天",
            }
        ),
        "ja" => format!(
            "{n}{}前",
            match unit {
                Minute => "分",
                Hour => "時間",
                Day => "日",
            }
        ),
        "ko" => format!(
            "{n}{} 전",
            match unit {
                Minute => "분",
                Hour => "시간",
                Day => "일",
            }
        ),
        "de" => format!(
            "vor {n} {}",
            match unit {
                Minute => "Min.",
                Hour => "Std.",
                Day => "T.",
            }
        ),
        "fr" => format!(
            "il y a {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "j",
            }
        ),
        "es" => format!(
            "hace {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "d",
            }
        ),
        "pt-BR" => format!(
            "há {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "d",
            }
        ),
        _ => format!(
            "{n}{} ago",
            match unit {
                Minute => "m",
                Hour => "h",
                Day => "d",
            }
        ),
    }
}

/// `Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(0, "second")`.
pub fn relative_now() -> &'static str {
    let code = CURRENT.with(|c| c.borrow().clone());
    match code.as_str() {
        "zh-Hans" => "现在",
        "ja" => "今",
        "ko" => "지금",
        "de" => "jetzt",
        "fr" => "maintenant",
        "es" => "ahora",
        "pt-BR" => "agora",
        _ => "now",
    }
}
/// `Intl.ListFormat(locale, { type: "conjunction" })` ("3 files and 2
/// searches", "A, B, and C", "A、B和C").
pub fn and_list(items: &[String]) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    and_list_in(&code, items)
}
fn and_list_in(code: &str, items: &[String]) -> String {
    // CLDR's standard list patterns: the separator between the items, the
    // one before the last of three or more, and the one between two.
    let (between, last, pair) = match code {
        "zh-Hans" => ("、", "和", "和"),
        "ja" => ("、", "、", "、"),
        "ko" => (", ", " 및 ", " 및 "),
        "de" => (", ", " und ", " und "),
        "fr" => (", ", " et ", " et "),
        "es" => (", ", " y ", " y "),
        "pt-BR" => (", ", " e ", " e "),
        _ => (", ", ", and ", " and "),
    };
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a}{pair}{b}"),
        [rest @ .., end] => format!("{}{last}{end}", rest.join(between)),
    }
}
/// `Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(n, "day")`
/// for today (0) and yesterday (-1).
pub fn relative_day(offset: i64) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    relative_day_in(&code, offset).to_owned()
}
fn relative_day_in(code: &str, offset: i64) -> &'static str {
    let (today, yesterday) = match code {
        "zh-Hans" => ("今天", "昨天"),
        "ja" => ("今日", "昨日"),
        "ko" => ("오늘", "어제"),
        "de" => ("heute", "gestern"),
        "fr" => ("aujourd’hui", "hier"),
        "es" => ("hoy", "ayer"),
        "pt-BR" => ("hoje", "ontem"),
        _ => ("today", "yesterday"),
    };
    if offset == 0 { today } else { yesterday }
}
/// `Intl.DateTimeFormat(locale, { month: "short", day: "numeric", year })`:
/// "Oct 23", "10月23日", "23. Okt."; the year only when given.
pub fn month_day(year: Option<i32>, month: u32, day: u32) -> String {
    let code = CURRENT.with(|c| c.borrow().clone());
    month_day_in(&code, year, month, day)
}
fn month_day_in(code: &str, year: Option<i32>, month: u32, day: u32) -> String {
    let short = |names: [&'static str; 12]| names[(month.clamp(1, 12) - 1) as usize];
    match (code, year) {
        ("zh-Hans" | "ja", None) => format!("{month}月{day}日"),
        ("zh-Hans" | "ja", Some(y)) => format!("{y}年{month}月{day}日"),
        ("ko", None) => format!("{month}월 {day}일"),
        ("ko", Some(y)) => format!("{y}년 {month}월 {day}일"),
        ("de", _) => {
            let m = short([
                "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.",
                "Nov.", "Dez.",
            ]);
            year.map_or(format!("{day}. {m}"), |y| format!("{day}. {m} {y}"))
        }
        ("fr", _) => {
            let m = short([
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ]);
            year.map_or(format!("{day} {m}"), |y| format!("{day} {m} {y}"))
        }
        ("es", _) => {
            let m = short([
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
            ]);
            year.map_or(format!("{day} {m}"), |y| format!("{day} {m} {y}"))
        }
        ("pt-BR", _) => {
            let m = short([
                "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.",
                "nov.", "dez.",
            ]);
            year.map_or(format!("{day} de {m}"), |y| format!("{day} de {m} de {y}"))
        }
        _ => {
            let m = short([
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]);
            year.map_or(format!("{m} {day}"), |y| format!("{m} {day}, {y}"))
        }
    }
}

#[cfg(test)]
mod unit_tests {
    /// `fixtures/ui/number-format-oracle.json`: Intl itself, in every
    /// product language.
    #[test]
    fn numbers_and_money_read_as_intl_writes_them() {
        let oracle: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/ui/number-format-oracle.json")).unwrap();
        let mut wrong = Vec::new();
        for case in oracle["cases"].as_array().unwrap() {
            let locale = case["locale"].as_str().unwrap();
            let value = case["value"].as_f64().unwrap();
            let actual = if case["kind"] == "percent" {
                super::format_percent_in(locale, value)
            } else if case["kind"] == "currency" {
                super::format_currency_in(
                    locale,
                    value,
                    case["currency"].as_str().unwrap(),
                    case["fraction"].as_u64().unwrap() as usize,
                )
            } else {
                super::format_decimal_in(locale, value, case["max"].as_u64().unwrap() as usize)
            };
            if actual != case["expected"].as_str().unwrap() {
                wrong.push(format!("{case} -> {actual:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
    #[test]
    fn days_and_dates_follow_intl() {
        use super::{month_day_in, relative_day_in};
        assert_eq!(relative_day_in("en", -1), "yesterday");
        assert_eq!(relative_day_in("zh-Hans", 0), "今天");
        assert_eq!(month_day_in("en", None, 10, 23), "Oct 23");
        assert_eq!(month_day_in("en", Some(2025), 1, 5), "Jan 5, 2025");
        assert_eq!(month_day_in("zh-Hans", None, 10, 23), "10月23日");
        assert_eq!(month_day_in("de", None, 3, 2), "2. März");
        assert_eq!(
            month_day_in("pt-BR", Some(2024), 10, 23),
            "23 de out. de 2024"
        );
    }
    /// `formatList`: Intl's conjunction, however many there are.
    #[test]
    fn lists_join_as_intl_list_format_does() {
        let names = |n: usize| {
            ["A", "B", "C", "D"][..n]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(super::and_list_in("en", &names(0)), "");
        assert_eq!(super::and_list_in("en", &names(1)), "A");
        assert_eq!(super::and_list_in("en", &names(2)), "A and B");
        assert_eq!(super::and_list_in("en", &names(4)), "A, B, C, and D");
        assert_eq!(super::and_list_in("zh-Hans", &names(2)), "A和B");
        assert_eq!(super::and_list_in("zh-Hans", &names(3)), "A、B和C");
        assert_eq!(super::and_list_in("ja", &names(3)), "A、B、C");
        assert_eq!(super::and_list_in("ko", &names(3)), "A, B 및 C");
        assert_eq!(super::and_list_in("de", &names(3)), "A, B und C");
        assert_eq!(super::and_list_in("fr", &names(3)), "A, B et C");
        assert_eq!(super::and_list_in("es", &names(2)), "A y B");
        assert_eq!(super::and_list_in("pt-BR", &names(3)), "A, B e C");
    }
    #[test]
    fn relative_past_follows_intl_relative_time_format() {
        use super::{TimeUnit::*, relative_past_in, relative_past_short_in};
        assert_eq!(relative_past_in("en", 1, Day), "1 day ago");
        assert_eq!(relative_past_in("en", 2, Minute), "2 minutes ago");
        assert_eq!(relative_past_in("zh-Hans", 3, Hour), "3小时前");
        assert_eq!(relative_past_in("de", 1, Day), "vor 1 Tag");
        assert_eq!(relative_past_in("fr", 1, Minute), "il y a 1 minute");
        assert_eq!(relative_past_in("ja", 5, Day), "5 日前");
        assert_eq!(relative_past_short_in("en", 4, Hour), "4h ago");
        assert_eq!(relative_past_short_in("en", 12, Minute), "12m ago");
        assert_eq!(relative_past_short_in("en", 3, Day), "3d ago");
        assert_eq!(relative_past_short_in("zh-Hans", 4, Hour), "4小时前");
        assert_eq!(relative_past_short_in("ja", 5, Day), "5日前");
        assert_eq!(relative_past_short_in("ko", 2, Hour), "2시간 전");
    }
    use super::*;

    /// `settingsVisualArchitecture`: every product locale carries the core
    /// Settings, Typography, Privacy, Local Agents, Agent file activity,
    /// Language and Local Project copy, and none the retired sidebar entries.
    #[test]
    fn core_settings_copy_is_complete_in_every_product_locale() {
        let mut present: Vec<String> = [
            "sidebar.localProject",
            "sidebar.privacy",
            "sidebar.projectInfo",
            "sidebar.localAgents",
            "sidebar.agents",
            "sidebar.createNew",
            "sidebar.typography",
            "general.title",
            "general.detail",
            "localAgents.title",
            "localAgents.detail",
            "localAgents.activeChat.title",
            "localAgents.toggle",
            "localAgents.history.title",
            "localAgents.history.detail",
            "localAgents.history.toggle",
            "localAgentHooks.title",
            "localAgentHooks.manage",
            "localAgentHooks.choose",
            "localAgentHooks.status.installed",
            "appearance.agentFileActivity.title",
        ]
        .map(String::from)
        .into();
        let groups: [(&str, &[&str]); 5] = [
            (
                "typography",
                &[
                    "title",
                    "detail",
                    "textSize.title",
                    "textSize.ariaLabel",
                    "textSize.scale.small",
                    "textSize.scale.medium",
                    "textSize.scale.large",
                    "textSize.useScale",
                    "preview.ariaLabel",
                    "preview.leftSidebar",
                    "preview.editor",
                    "preview.rightSidebar",
                    "preview.chat",
                    "preview.message",
                ],
            ),
            (
                "privacy",
                &[
                    "title",
                    "detail",
                    "productAnalyze.title",
                    "productAnalyze.detail",
                    "productAnalyze.error",
                    "productAnalyze.learnMore",
                ],
            ),
            (
                "appearance.agentFileActivity.permission",
                &[
                    "title",
                    "detail",
                    "accessTitle",
                    "accessDetail",
                    "localOnly",
                    "enable",
                    "enabling",
                    "error",
                ],
            ),
            (
                "language",
                &["selectorLabel", "system", "changing", "changeFailed"],
            ),
            (
                "localProject",
                &[
                    "title",
                    "detail",
                    "name",
                    "path",
                    "mode",
                    "modeLocal",
                    "status",
                    "protected",
                    "recentWorkspace",
                    "unlink.title",
                    "unlink.action",
                    "unlink.progress",
                    "unlink.confirm",
                ],
            ),
        ];
        for (group, keys) in groups {
            present.extend(keys.iter().map(|key| format!("{group}.{key}")));
        }
        let retired = [
            "sidebar.language",
            "sidebar.editor",
            "sidebar.defaultApps",
            "sidebar.localAgentHooks",
        ];
        let catalogs = data()["catalogs"].as_object().unwrap();
        assert_eq!(catalogs.len(), 8);
        for (locale, catalog) in catalogs {
            for key in &present {
                assert!(
                    catalog[format!("settings.{key}")]
                        .as_str()
                        .is_some_and(|text| !text.is_empty()),
                    "{locale}: settings.{key}"
                );
            }
            for key in retired {
                assert!(
                    catalog[format!("settings.{key}")].is_null(),
                    "{locale}: settings.{key}"
                );
            }
        }
    }
    /// `DesktopLocaleService`: the system's first supported language is
    /// chosen (regional tags fall back to their language), the OS is
    /// followed only while the preference is System, an unsupported
    /// preference is not kept, and a locale whose release flag is off is
    /// neither offered nor resolved for the system.
    #[test]
    fn the_system_language_is_followed_only_while_the_preference_is_system() {
        let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve_system(&langs(&["fr-CA", "en-US"])), "fr");
        assert_eq!(
            resolve_preference("system", &langs(&["zh-TW", "es-MX"])),
            "es"
        );
        assert_eq!(resolve_preference("system", &langs(&["ja-JP"])), "ja");
        assert_eq!(resolve_preference("ko", &langs(&["fr-FR"])), "ko");
        assert_eq!(resolve_preference("it", &langs(&["de-DE"])), "de");
        let fr = Locale { code: "fr".into() };
        assert_eq!(fr.text("native.dock.newWindow"), "Nouvelle fenêtre");
        assert_eq!(fr.text("native.menu.file"), "Fichier");
        let mut manifest = data().clone();
        for entry in manifest["locales"].as_array_mut().unwrap() {
            if entry["locale"] == "es" {
                entry["productionReady"] = false.into();
            }
        }
        let choices: Vec<&str> = ready(&manifest).map(|(id, _)| id).collect();
        assert!(!choices.contains(&"es") && choices.contains(&"fr"));
        assert_eq!(resolve_among(&choices, &langs(&["es-MX", "en-US"])), "en");
    }
    #[test]
    fn languages_come_from_product_and_invalid_updates_keep_previous_state() {
        let mut locale = Locale { code: "en".into() };
        assert_eq!(Locale::choices().count(), 8);
        assert!(locale.set("zh-Hans"));
        assert_eq!(locale.text("settings.general.title"), "通用");
        assert!(!locale.set("unknown"));
        assert_eq!(locale.code, "zh-Hans");
        assert!(!locale.set("zh-Hans"));
    }
    #[test]
    fn icu_subset_matches_product_catalog_usage() {
        let en = Locale { code: "en".into() };
        assert_eq!(
            en.format("agent.header.newSession", &[("agent", "Codex".into())]),
            "New Codex session"
        );
        assert_eq!(
            en.format("workspace.node.deleteItems", &[("count", 1usize.into())]),
            "Delete item"
        );
        assert_eq!(
            en.format("workspace.node.deleteItems", &[("count", 3usize.into())]),
            "Delete 3 items"
        );
        assert_eq!(
            en.format("agent.reference.batchResult", &[("count", 0usize.into())]),
            "Added no references."
        );
        let zh = Locale {
            code: "zh-Hans".into(),
        };
        assert!(
            zh.format("workspace.node.deleteItems", &[("count", 1usize.into())])
                .contains('1')
        );
        assert_eq!(format_message("{x}", &[], "en"), "{x}");
        // `select`: the matching branch, else `other`; nested arguments render.
        let select = "{kind, select, folder {Folder {name}} file {File} other {Item}}";
        let kind =
            |k: &str| format_message(select, &[("kind", k.into()), ("name", "docs".into())], "en");
        assert_eq!(kind("folder"), "Folder docs");
        assert_eq!(kind("file"), "File");
        assert_eq!(kind("link"), "Item");
        let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve_system(&langs(&["zh-Hans-CN", "en"])), "zh-Hans");
        assert_eq!(resolve_system(&langs(&["pt-PT"])), "pt-BR");
        assert_eq!(resolve_system(&langs(&["de-AT"])), "de");
        assert_eq!(resolve_system(&langs(&["xx"])), "en");
        assert_eq!(resolve_preference("ja", &[]), "ja");
        // Every native-only message exists in every production locale.
        let en = native()["catalogs"]["en"].as_object().unwrap();
        for (code, _) in Locale::choices() {
            let catalog = native()["catalogs"][code].as_object().unwrap();
            for key in en.keys() {
                assert!(catalog.contains_key(key), "{code} lacks {key}");
            }
        }
    }
    #[test]
    fn workers_inherit_the_spawning_locale() {
        // Runs on its own thread so the per-thread locale does not leak.
        std::thread::spawn(|| {
            set_current("zh-Hans");
            let (tx, rx) = std::sync::mpsc::channel();
            spawn(move || {
                let _ = tx.send(t("native.workspace.nameExists"));
            })
            .join()
            .unwrap();
            assert_eq!(rx.recv().unwrap(), "已存在同名项目。");
            let plain = std::thread::spawn(|| t("native.workspace.nameExists"));
            assert_ne!(plain.join().unwrap(), "已存在同名项目。");
        })
        .join()
        .unwrap();
    }
    #[test]
    fn sign_in_explainer_messages_resolve_in_every_product_locale() {
        let keys = [
            "cloud.auth.explainer.dots",
            "cloud.auth.explainer.cloud.label",
            "cloud.auth.explainer.cloud.title",
            "cloud.auth.explainer.cloud.body",
            "cloud.auth.explainer.share.label",
            "cloud.auth.explainer.share.title",
            "cloud.auth.explainer.share.body",
            "cloud.auth.explainer.submit",
            "cloud.auth.explainer.later",
            "onboarding.value.folder",
            "onboarding.value.scene.dashboard",
            "onboarding.value.scene.changedBy",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    #[test]
    fn onboarding_home_messages_resolve_in_every_product_locale() {
        let keys = [
            "onboarding.agents.cloud",
            "onboarding.agents.connect",
            "onboarding.agents.connected",
            "onboarding.agents.lastActive",
            "onboarding.agents.start",
            "onboarding.agentStart.promptLabel",
            "onboarding.agentStart.promptPlaceholder",
            "onboarding.agentStart.note",
            "onboarding.agentStart.submit",
            "onboarding.sharing.thisMac",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    #[test]
    fn cloud_computer_screen_messages_resolve_in_every_product_locale() {
        let keys = [
            "cloud.sandbox.screen.label",
            "cloud.sandbox.screen.open",
            "cloud.sandbox.screen.preview-note",
            "cloud.sandbox.screen.not-installed",
            "cloud.sandbox.screen.install",
            "cloud.sandbox.screen.install-pending",
            "cloud.sandbox.screen.stream-off",
            "cloud.sandbox.screen.stream-on",
            "cloud.sandbox.screen.unavailable",
            "cloud.sandbox.screen.asleep",
            "cloud.sandbox.screen.wake",
            "cloud.sandbox.screen.connecting",
            "cloud.sandbox.screen.disconnected",
            "cloud.sandbox.screen.retry",
            "cloud.settings.tab.computer",
            "cloud.settings.computer.title",
            "cloud.settings.computer.detail",
            "cloud.settings.computer.desktop",
            "cloud.settings.computer.desktopHelp",
            "cloud.settings.computer.desktopPending",
            "cloud.settings.computer.stream",
            "cloud.settings.computer.streamHelp",
            "cloud.settings.computer.failed",
            "settings.experimental.cloudComputerScreen.title",
            "settings.experimental.cloudComputerScreen.detail",
            "settings.experimental.isolatedAgentSandboxes.title",
            "settings.experimental.isolatedAgentSandboxes.detail",
            "settings.experimental.hiddenHeader.title",
            "settings.experimental.hiddenHeader.detail",
            "cloud.settings.computer.isolatedAgents",
            "cloud.settings.computer.isolatedAgentsHelp",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    /// `cloudOpeningFailureClassification`: every message the opening table
    /// names, and the diagnostic copy, exists in every product locale.
    #[test]
    fn cloud_opening_failure_copy_exists_in_every_product_locale() {
        let keys = [
            "message.workspace-start-timeout",
            "message.workspace-preparing",
            "message.workspace-connection-unavailable",
            "message.workspace-open-failed",
            "message.workspace-changed",
            "message.workspace-disk-lost",
            "message.workspace-recovery-required",
            "message.workspace-plan-required",
            "message.workspace-access-denied",
            "message.project-unavailable",
            "message.workspace-not-configured",
            "opening.failedTitle",
            "opening.diagnosticCode",
            "opening.diagnosticRequest",
            "opening.copyDiagnostic",
            "opening.diagnosticCopied",
        ];
        let catalogs = data()["catalogs"].as_object().unwrap();
        assert_eq!(catalogs.len(), 8);
        for (locale, catalog) in catalogs {
            for key in keys {
                assert!(
                    catalog[format!("cloud.{key}")].is_string(),
                    "{locale}: cloud.{key}"
                );
            }
        }
    }
    #[test]
    fn computer_mode_messages_resolve_in_every_product_locale() {
        let keys = [
            "onboarding.computerMode.sectionTitle",
            "onboarding.computerMode.createAction",
            "onboarding.computerMode.thisMacTitle",
            "onboarding.computerMode.thisComputerTitle",
            "onboarding.computerMode.emptyOnDevice",
            "onboarding.computerMode.plainFolders.title",
            "onboarding.computerMode.plainFolders.hint",
            "onboarding.computerMode.status.running",
            "onboarding.computerMode.status.provisioning",
            "onboarding.computerMode.status.asleep",
            "onboarding.computerMode.dialog.title",
            "onboarding.computerMode.dialog.whereLabel",
            "onboarding.computerMode.dialog.cloudTitle",
            "onboarding.computerMode.dialog.cloudDetail",
            "onboarding.computerMode.dialog.cloudUnavailable",
            "onboarding.computerMode.dialog.onDeviceTitle",
            "onboarding.computerMode.dialog.onDeviceDetail",
            "onboarding.computerMode.dialog.runtimeReady",
            "onboarding.computerMode.dialog.runtimeManaged",
            "onboarding.computerMode.dialog.nameLabel",
            "onboarding.computerMode.dialog.defaultName",
            "onboarding.computerMode.dialog.submit",
            "onboarding.computerMode.dialog.submitting",
            "onboarding.computerMode.screen.asleepNote",
            "onboarding.computerMode.screen.wakeAction",
            "onboarding.computerMode.screen.sleepAction",
            "onboarding.computerMode.screen.provisioningNote",
            "onboarding.computerMode.screen.workspaceReadyNote",
            "onboarding.computerMode.screen.startDesktopAction",
            "settings.experimental.computerMode.title",
            "settings.experimental.computerMode.detail",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn space_livery_and_presence_messages_resolve_in_every_product_locale() {
        let keys = [
            "settings.space.livery.title",
            "settings.space.livery.description",
            "settings.space.livery.current",
            "settings.space.livery.currentHint",
            "settings.space.livery.reroll",
            "settings.space.livery.family.camo",
            "settings.space.livery.family.stars",
            "settings.space.livery.family.tartan",
            "settings.space.livery.family.topo",
            "settings.space.livery.family.crackle",
            "settings.space.livery.family.signal",
            "settings.space.livery.customize",
            "cloud.presence.tooltip",
            "cloud.presence.popoverTitle",
            "cloud.presence.onlineCount",
            "cloud.presence.you",
            "cloud.presence.working",
            "cloud.presence.idle",
            "cloud.presence.awayCount",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn ade_files_browser_messages_resolve_in_every_product_locale() {
        let keys = [
            "ade.files.back",
            "ade.files.forward",
            "ade.files.view.icons",
            "ade.files.view.list",
            "ade.files.view.outline",
            "ade.files.search",
            "ade.files.searchPlaceholder",
            "ade.files.col.name",
            "ade.files.col.modified",
            "ade.files.col.size",
            "ade.files.today",
            "ade.files.yesterday",
            "ade.files.itemCount",
            "ade.files.loading",
            "ade.files.emptyFolder",
            "ade.files.noMatches",
            "ade.switch.connectingMachine",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn left_sidebar_feature_messages_resolve_in_every_product_locale() {
        let keys = [
            "settings.experimental.groups.leftSidebar",
            "settings.experimental.leftSidebarCardMark.title",
            "settings.experimental.leftSidebarCardMark.detail",
            "settings.experimental.leftSidebarCardMark.badge",
            "settings.experimental.leftSidebarCardMark.minimap",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn ade_new_machine_messages_resolve_in_every_product_locale() {
        let keys = [
            "ade.newMachine.title",
            "ade.newMachine.alreadyYours",
            "ade.newMachine.for",
            "ade.newMachine.justMe",
            "ade.newMachine.justMeDetail",
            "ade.newMachine.teamDetail",
            "ade.newMachine.withScreen",
            "ade.newMachine.withScreenDetail",
            "ade.newMachine.note",
            "ade.newMachine.cancel",
            "ade.newMachine.turnOn",
            "ade.newMachine.turningOn",
            "ade.newMachine.creatingBadge",
            "ade.newMachine.justForYou",
            "ade.newMachine.forTeam",
            "ade.newMachine.withScreenSuffix",
            "ade.newMachine.step.getting",
            "ade.newMachine.step.workspace",
            "ade.newMachine.step.connecting",
            "ade.newMachine.detail.creatingRecord",
            "ade.newMachine.detail.configuringAccess",
            "ade.newMachine.detail.queueing",
            "ade.newMachine.detail.provisioningVm",
            "ade.newMachine.detail.startingServices",
            "ade.newMachine.detail.initializingWorkspace",
            "ade.newMachine.detail.verifyingConnection",
            "ade.newMachine.bootNote",
            "ade.newMachine.keepWorking",
            "ade.newMachine.retry",
            "ade.newMachine.noSpaceAvailable",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn cloud_agent_compute_messages_complete_and_zh_free_of_engineering_jargon() {
        let keys = [
            "cloud.personalAgent.authUnknownHint",
            "cloud.personalAgent.authUnknownNotice",
            "cloud.agentCompute.setup.step1",
            "cloud.agentCompute.setup.step2",
            "cloud.agentCompute.setup.installTitle",
            "cloud.agentCompute.setup.loginTitle",
            "cloud.agentCompute.setup.installedDone",
            "cloud.agentCompute.setup.installing",
            "cloud.agentCompute.setup.installFailed",
            "cloud.agentCompute.setup.installButton",
            "cloud.agentCompute.setup.waitingInstall",
            "cloud.agentCompute.setup.loginBrowser",
            "cloud.agentCompute.setup.loginDevice",
            "cloud.agentCompute.setup.waitingBrowser",
            "cloud.agentCompute.setup.checkingAuth",
            "cloud.agentCompute.setup.preparing",
            "cloud.agentCompute.setup.composerLocked",
            "cloud.agentCompute.error.signInCloudFirst",
            "cloud.agentCompute.error.startingOrReconnecting",
            "cloud.agentCompute.error.connectionInterrupted",
            "cloud.agentCompute.error.restarting",
            "cloud.agentCompute.error.runtimeUpdating",
            "cloud.agentCompute.error.commandFailed",
            "cloud.agentCompute.error.paused",
            "cloud.agentCompute.error.accessDenied",
            "cloud.agentCompute.error.temporarilyUnavailable",
            "cloud.agentCompute.error.requestFailed",
            "cloud.agentCompute.error.unexpectedResponse",
            "cloud.agentCompute.error.unknownOutcome",
            "cloud.agentCompute.error.billingDisabled",
            "cloud.agentCompute.error.projectLimitReached",
            "cloud.agentCompute.error.startFailed",
            "cloud.agentCompute.error.startTimedOut",
            "cloud.agentCompute.error.streamConnectFailed",
            "cloud.agentCompute.error.localRuntimeFailed",
            "cloud.agentCompute.error.authUrlMissing",
            "cloud.agentCompute.error.authModeUnsupported",
            "cloud.agentCompute.error.authTimedOut",
            "cloud.agentCompute.error.authPortBusy",
            "cloud.agentCompute.error.authCancelled",
            "cloud.agentCompute.error.authMalformedRedirect",
            "cloud.agentCompute.error.authRelayFailed",
            "cloud.agentCompute.error.browserOpenFailed",
            "cloud.agentCompute.error.deviceAuthFailed",
            "cloud.agentCompute.error.authStillLoggedOut",
            "cloud.agentCompute.error.logoutStillSignedIn",
            "cloud.agentCompute.error.noModelsLoaded",
        ];
        let forbidden_zh = ["VM", "exec", "stream", "HTTP"];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
                if code.starts_with("zh") {
                    for term in forbidden_zh {
                        assert!(
                            !value
                                .to_ascii_lowercase()
                                .contains(&term.to_ascii_lowercase()),
                            "Chinese copy for {key} ({code}) contains forbidden term {term}: {value}"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    /// Every message the native code names literally exists somewhere: in a
    /// product catalog, the asset projection, or the native catalog. A key
    /// the product dropped shows as itself, so it fails here instead.
    #[test]
    fn every_literal_message_key_resolves() {
        let pattern = regex::Regex::new(
            r#"\b(?:t|tr|tf)\(\s*"([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)+)""#,
        )
        .unwrap();
        let known = |key: &str| {
            data()["catalogs"]["en"][key].is_string() || native()["catalogs"]["en"][key].is_string()
        };
        let mut missing = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src"
        ))];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for found in pattern.captures_iter(&source) {
                        let key = &found[1];
                        if !known(key) {
                            missing.push(format!("{}: {key}", path.display()));
                        }
                    }
                }
            }
        }
        missing.sort();
        assert!(
            missing.is_empty(),
            "unknown message keys:\n{}",
            missing.join("\n")
        );
    }
}
