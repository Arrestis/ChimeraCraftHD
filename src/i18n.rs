//! Interface-language support for the encoder window.
//!
//! The language picker lives in the menu bar as a drop-down menu (the
//! mouth icon that used to sit beside it has been removed). Clicking the
//! drop-down opens a searchable list of every ISO 639-1 language; picking
//! one repaints the main menus, panel titles, table headers and status
//! words in that language. Languages without a full translation table fall
//! back to English words (the language name/code in the list still changes).

/// One entry in the language drop-down: ISO 639-1 code, English name and
/// the name in the language itself.
pub struct LangDef {
    pub code: &'static str,
    pub english: &'static str,
    pub native: &'static str,
}

/// Every ISO 639-1 language code (184 "known" languages).
pub static LANGUAGES: &[LangDef] = &[
    LangDef { code: "aa", english: "Afar", native: "Afar" },
    LangDef { code: "ab", english: "Abkhaz", native: "Аҧсуа" },
    LangDef { code: "ae", english: "Avestan", native: "Avesta" },
    LangDef { code: "af", english: "Afrikaans", native: "Afrikaans" },
    LangDef { code: "ak", english: "Akan", native: "Akan" },
    LangDef { code: "am", english: "Amharic", native: "አማርኛ" },
    LangDef { code: "an", english: "Aragonese", native: "Aragonés" },
    LangDef { code: "ar", english: "Arabic", native: "العربية" },
    LangDef { code: "as", english: "Assamese", native: "অসমীয়া" },
    LangDef { code: "av", english: "Avaric", native: "Авар" },
    LangDef { code: "ay", english: "Aymara", native: "Aymar aru" },
    LangDef { code: "az", english: "Azerbaijani", native: "Azərbaycan" },
    LangDef { code: "ba", english: "Bashkir", native: "Башҡорт" },
    LangDef { code: "be", english: "Belarusian", native: "Беларуская" },
    LangDef { code: "bg", english: "Bulgarian", native: "Български" },
    LangDef { code: "bh", english: "Bihari", native: "भोजपुरी" },
    LangDef { code: "bi", english: "Bislama", native: "Bislama" },
    LangDef { code: "bm", english: "Bambara", native: "Bambara" },
    LangDef { code: "bn", english: "Bengali", native: "বাংলা" },
    LangDef { code: "bo", english: "Tibetan", native: "བོད་སྐད" },
    LangDef { code: "br", english: "Breton", native: "Brezhoneg" },
    LangDef { code: "bs", english: "Bosnian", native: "Bosanski" },
    LangDef { code: "ca", english: "Catalan", native: "Català" },
    LangDef { code: "ce", english: "Chechen", native: "Нохчийн" },
    LangDef { code: "ch", english: "Chamorro", native: "Chamoru" },
    LangDef { code: "co", english: "Corsican", native: "Corsu" },
    LangDef { code: "cr", english: "Cree", native: "ᐃᓂᓇᐍᐏᐣ" },
    LangDef { code: "cs", english: "Czech", native: "Čeština" },
    LangDef { code: "cu", english: "Church Slavic", native: "Словеньскъ" },
    LangDef { code: "cv", english: "Chuvash", native: "Чӑваш" },
    LangDef { code: "cy", english: "Welsh", native: "Cymraeg" },
    LangDef { code: "da", english: "Danish", native: "Dansk" },
    LangDef { code: "de", english: "German", native: "Deutsch" },
    LangDef { code: "dv", english: "Divehi", native: "ދިވެހި" },
    LangDef { code: "dz", english: "Dzongkha", native: "རྫོང་ཁ" },
    LangDef { code: "ee", english: "Ewe", native: "Èʋegbe" },
    LangDef { code: "el", english: "Greek", native: "Ελληνικά" },
    LangDef { code: "en", english: "English", native: "English" },
    LangDef { code: "eo", english: "Esperanto", native: "Esperanto" },
    LangDef { code: "es", english: "Spanish", native: "Español" },
    LangDef { code: "et", english: "Estonian", native: "Eesti" },
    LangDef { code: "eu", english: "Basque", native: "Euskara" },
    LangDef { code: "fa", english: "Persian", native: "فارسی" },
    LangDef { code: "ff", english: "Fulah", native: "Fulfulde" },
    LangDef { code: "fi", english: "Finnish", native: "Suomi" },
    LangDef { code: "fj", english: "Fijian", native: "Vosa Vakaviti" },
    LangDef { code: "fo", english: "Faroese", native: "Føroyskt" },
    LangDef { code: "fr", english: "French", native: "Français" },
    LangDef { code: "fy", english: "Western Frisian", native: "Frysk" },
    LangDef { code: "ga", english: "Irish", native: "Gaeilge" },
    LangDef { code: "gd", english: "Scottish Gaelic", native: "Gàidhlig" },
    LangDef { code: "gl", english: "Galician", native: "Galego" },
    LangDef { code: "gn", english: "Guarani", native: "Avañe'ẽ" },
    LangDef { code: "gu", english: "Gujarati", native: "ગુજરાતી" },
    LangDef { code: "gv", english: "Manx", native: "Gaelg" },
    LangDef { code: "ha", english: "Hausa", native: "Hausa" },
    LangDef { code: "he", english: "Hebrew", native: "עברית" },
    LangDef { code: "hi", english: "Hindi", native: "हिन्दी" },
    LangDef { code: "ho", english: "Hiri Motu", native: "Hiri Motu" },
    LangDef { code: "hr", english: "Croatian", native: "Hrvatski" },
    LangDef { code: "ht", english: "Haitian Creole", native: "Kreyòl" },
    LangDef { code: "hu", english: "Hungarian", native: "Magyar" },
    LangDef { code: "hy", english: "Armenian", native: "Հայերեն" },
    LangDef { code: "hz", english: "Herero", native: "Otjiherero" },
    LangDef { code: "ia", english: "Interlingua", native: "Interlingua" },
    LangDef { code: "id", english: "Indonesian", native: "Bahasa Indonesia" },
    LangDef { code: "ie", english: "Interlingue", native: "Interlingue" },
    LangDef { code: "ig", english: "Igbo", native: "Igbo" },
    LangDef { code: "ii", english: "Sichuan Yi", native: "ꆈꌠ" },
    LangDef { code: "ik", english: "Inupiaq", native: "Iñupiaq" },
    LangDef { code: "io", english: "Ido", native: "Ido" },
    LangDef { code: "is", english: "Icelandic", native: "Íslenska" },
    LangDef { code: "it", english: "Italian", native: "Italiano" },
    LangDef { code: "iu", english: "Inuktitut", native: "ᐃᓄᒃᑎᑐᑦ" },
    LangDef { code: "ja", english: "Japanese", native: "日本語" },
    LangDef { code: "jv", english: "Javanese", native: "Basa Jawa" },
    LangDef { code: "ka", english: "Georgian", native: "ქართული" },
    LangDef { code: "kg", english: "Kongo", native: "Kikongo" },
    LangDef { code: "ki", english: "Kikuyu", native: "Gĩkũyũ" },
    LangDef { code: "kj", english: "Kuanyama", native: "Kuanyama" },
    LangDef { code: "kk", english: "Kazakh", native: "Қазақша" },
    LangDef { code: "kl", english: "Kalaallisut", native: "Kalaallisut" },
    LangDef { code: "km", english: "Khmer", native: "ខ្មែរ" },
    LangDef { code: "kn", english: "Kannada", native: "ಕನ್ನಡ" },
    LangDef { code: "ko", english: "Korean", native: "한국어" },
    LangDef { code: "kr", english: "Kanuri", native: "Kanuri" },
    LangDef { code: "ks", english: "Kashmiri", native: "कश्मीरी" },
    LangDef { code: "ku", english: "Kurdish", native: "Kurdî" },
    LangDef { code: "kv", english: "Komi", native: "Коми" },
    LangDef { code: "kw", english: "Cornish", native: "Kernewek" },
    LangDef { code: "ky", english: "Kyrgyz", native: "Кыргызча" },
    LangDef { code: "la", english: "Latin", native: "Latina" },
    LangDef { code: "lb", english: "Luxembourgish", native: "Lëtzebuergesch" },
    LangDef { code: "lg", english: "Ganda", native: "Luganda" },
    LangDef { code: "li", english: "Limburgish", native: "Limburgs" },
    LangDef { code: "ln", english: "Lingala", native: "Lingála" },
    LangDef { code: "lo", english: "Lao", native: "ລາວ" },
    LangDef { code: "lt", english: "Lithuanian", native: "Lietuvių" },
    LangDef { code: "lu", english: "Luba-Katanga", native: "Kiluba" },
    LangDef { code: "lv", english: "Latvian", native: "Latviešu" },
    LangDef { code: "mg", english: "Malagasy", native: "Malagasy" },
    LangDef { code: "mh", english: "Marshallese", native: "Kajin M̧ajeļ" },
    LangDef { code: "mi", english: "Maori", native: "Māori" },
    LangDef { code: "mk", english: "Macedonian", native: "Македонски" },
    LangDef { code: "ml", english: "Malayalam", native: "മലയാളം" },
    LangDef { code: "mn", english: "Mongolian", native: "Монгол" },
    LangDef { code: "mr", english: "Marathi", native: "मराठी" },
    LangDef { code: "ms", english: "Malay", native: "Bahasa Melayu" },
    LangDef { code: "mt", english: "Maltese", native: "Malti" },
    LangDef { code: "my", english: "Burmese", native: "မြန်မာ" },
    LangDef { code: "na", english: "Nauru", native: "Dorerin Naoero" },
    LangDef { code: "nb", english: "Norwegian Bokmål", native: "Bokmål" },
    LangDef { code: "nd", english: "North Ndebele", native: "isiNdebele" },
    LangDef { code: "ne", english: "Nepali", native: "नेपाली" },
    LangDef { code: "ng", english: "Ndonga", native: "Oshiwambo" },
    LangDef { code: "nl", english: "Dutch", native: "Nederlands" },
    LangDef { code: "nn", english: "Norwegian Nynorsk", native: "Nynorsk" },
    LangDef { code: "no", english: "Norwegian", native: "Norsk" },
    LangDef { code: "nr", english: "South Ndebele", native: "isiNdebele" },
    LangDef { code: "nv", english: "Navajo", native: "Diné bizaad" },
    LangDef { code: "ny", english: "Nyanja", native: "Chichewa" },
    LangDef { code: "oc", english: "Occitan", native: "Occitan" },
    LangDef { code: "oj", english: "Ojibwe", native: "ᐊᓂᔑᓈᐯᒧᐎᓐ" },
    LangDef { code: "om", english: "Oromo", native: "Afaan Oromoo" },
    LangDef { code: "or", english: "Odia", native: "ଓଡ଼ିଆ" },
    LangDef { code: "os", english: "Ossetian", native: "Ирон" },
    LangDef { code: "pa", english: "Punjabi", native: "ਪੰਜਾਬੀ" },
    LangDef { code: "pi", english: "Pali", native: "पाऴि" },
    LangDef { code: "pl", english: "Polish", native: "Polski" },
    LangDef { code: "ps", english: "Pashto", native: "پښتو" },
    LangDef { code: "pt", english: "Portuguese", native: "Português" },
    LangDef { code: "qu", english: "Quechua", native: "Runa Simi" },
    LangDef { code: "rm", english: "Romansh", native: "Rumantsch" },
    LangDef { code: "rn", english: "Rundi", native: "Ikirundi" },
    LangDef { code: "ro", english: "Romanian", native: "Română" },
    LangDef { code: "ru", english: "Russian", native: "Русский" },
    LangDef { code: "rw", english: "Kinyarwanda", native: "Kinyarwanda" },
    LangDef { code: "sa", english: "Sanskrit", native: "संस्कृतम्" },
    LangDef { code: "sc", english: "Sardinian", native: "Sardu" },
    LangDef { code: "sd", english: "Sindhi", native: "سنڌي" },
    LangDef { code: "se", english: "Northern Sami", native: "Davvisámegiella" },
    LangDef { code: "sg", english: "Sango", native: "Sango" },
    LangDef { code: "si", english: "Sinhala", native: "සිංහල" },
    LangDef { code: "sk", english: "Slovak", native: "Slovenčina" },
    LangDef { code: "sl", english: "Slovenian", native: "Slovenščina" },
    LangDef { code: "sm", english: "Samoan", native: "Gagana Samoa" },
    LangDef { code: "sn", english: "Shona", native: "chiShona" },
    LangDef { code: "so", english: "Somali", native: "Soomaali" },
    LangDef { code: "sq", english: "Albanian", native: "Shqip" },
    LangDef { code: "sr", english: "Serbian", native: "Српски" },
    LangDef { code: "ss", english: "Swati", native: "siSwati" },
    LangDef { code: "st", english: "Southern Sotho", native: "Sesotho" },
    LangDef { code: "su", english: "Sundanese", native: "Basa Sunda" },
    LangDef { code: "sv", english: "Swedish", native: "Svenska" },
    LangDef { code: "sw", english: "Swahili", native: "Kiswahili" },
    LangDef { code: "ta", english: "Tamil", native: "தமிழ்" },
    LangDef { code: "te", english: "Telugu", native: "తెలుగు" },
    LangDef { code: "tg", english: "Tajik", native: "Тоҷикӣ" },
    LangDef { code: "th", english: "Thai", native: "ไทย" },
    LangDef { code: "ti", english: "Tigrinya", native: "ትግርኛ" },
    LangDef { code: "tk", english: "Turkmen", native: "Türkmen" },
    LangDef { code: "tl", english: "Tagalog", native: "Tagalog" },
    LangDef { code: "tn", english: "Tswana", native: "Setswana" },
    LangDef { code: "to", english: "Tonga", native: "Lea Faka-Tonga" },
    LangDef { code: "tr", english: "Turkish", native: "Türkçe" },
    LangDef { code: "ts", english: "Tsonga", native: "Xitsonga" },
    LangDef { code: "tt", english: "Tatar", native: "Татар" },
    LangDef { code: "ty", english: "Tahitian", native: "Reo Tahiti" },
    LangDef { code: "ug", english: "Uyghur", native: "ئۇيغۇرچە" },
    LangDef { code: "uk", english: "Ukrainian", native: "Українська" },
    LangDef { code: "ur", english: "Urdu", native: "اردو" },
    LangDef { code: "uz", english: "Uzbek", native: "Oʻzbek" },
    LangDef { code: "ve", english: "Venda", native: "Tshivenḓa" },
    LangDef { code: "vi", english: "Vietnamese", native: "Tiếng Việt" },
    LangDef { code: "wa", english: "Walloon", native: "Walon" },
    LangDef { code: "wo", english: "Wolof", native: "Wolof" },
    LangDef { code: "xh", english: "Xhosa", native: "isiXhosa" },
    LangDef { code: "yi", english: "Yiddish", native: "ייִדיש" },
    LangDef { code: "yo", english: "Yoruba", native: "Yorùbá" },
    LangDef { code: "za", english: "Zhuang", native: "Vahcuengh" },
    LangDef { code: "zh", english: "Chinese", native: "中文" },
    LangDef { code: "zu", english: "Zulu", native: "isiZulu" },
];

/// (English name, native name) for a code, English for unknown codes.
pub fn language_name(code: &str) -> (&'static str, &'static str) {
    LANGUAGES
        .iter()
        .find(|l| l.code == code)
        .map(|l| (l.english, l.native))
        .unwrap_or(("English", "English"))
}

/// The English keys, in a fixed order; each translation array below uses
/// the same order. An array may stop early — missing entries fall back to
/// the English key.
static KEYS: &[&str] = &[
    "File",                    // 0
    "Edit",                    // 1
    "Preset",                  // 2
    "Window",                  // 3
    "Help",                    // 4
    "Queue",                   // 5
    "Encoding",                // 6
    "Preset Browser",          // 7
    "Watch Folders",           // 8
    "Path Mapping",            // 9
    "Format",                  // 10
    "Output File",             // 11
    "Status",                  // 12
    "Ready",                   // 13
    "Not currently encoding.", // 14
    "Preset Name",             // 15
    "Frame Size",              // 16
    "Frame Rate",              // 17
    "Apply Preset",            // 18
    "Auto-Encode Watch Folders", // 19
    "Filter queue",            // 20
    "Search presets",          // 21
    "Interface language",      // 22
    "Search languages",        // 23
    "Start Queue",             // 24
    "Pause Encoding",          // 25
    "Stop Encoding",           // 26
    "Exit",                    // 27
    "Add Source...",           // 28
    "Add",                     // 29
    "Output Folder",           // 30
    "System Presets",          // 31
    "User Presets & Groups",   // 32
    "Duplicate",               // 33
    "Import",                  // 34
    "Remove from Queue",       // 35
    "Clear Queue",             // 36
    "Browse Files...",         // 37
    "Search Files",            // 38
    "Muxer",                   // 39
    "About ChimeraCraftHD...",   // 40
];

static DICTS: &[(&str, &[&str])] = &[
    // Spanish
    ("es", &["Archivo","Editar","Preajuste","Ventana","Ayuda","Cola","Codificación","Explorador de preajustes","Carpetas vigiladas","Asignación de rutas","Formato","Archivo de salida","Estado","Listo","No se está codificando actualmente.","Nombre del preajuste","Tamaño del fotograma","Velocidad de fotogramas","Aplicar preajuste","Codificar automáticamente carpetas vigiladas","Filtrar cola","Buscar preajustes","Idioma de la interfaz","Buscar idiomas","Iniciar cola","Pausar codificación","Detener codificación","Salir","Añadir origen...","Añadir","Carpeta de salida","Preajustes del sistema","Preajustes y grupos del usuario","Duplicar","Importar","Quitar de la cola","Limpiar cola","Examinar archivos...","Buscar archivos","Mezclador","Acerca de ChimeraCraftHD..."]),
    // French
    ("fr", &["Fichier","Édition","Préréglage","Fenêtre","Aide","File d'attente","Encodage","Navigateur de préréglages","Dossiers surveillés","Correspondance de chemins","Format","Fichier de sortie","Statut","Prêt","Aucun encodage en cours.","Nom du préréglage","Taille d'image","Images par seconde","Appliquer le préréglage","Encoder automatiquement les dossiers surveillés","Filtrer la file","Rechercher des préréglages","Langue de l'interface","Rechercher des langues","Démarrer la file","Suspendre l'encodage","Arrêter l'encodage","Quitter","Ajouter une source...","Ajouter","Dossier de sortie","Préréglages système","Préréglages et groupes utilisateur","Dupliquer","Importer","Retirer de la file","Vider la file","Parcourir les fichiers...","Rechercher des fichiers","Mixeur","À propos de ChimeraCraftHD..."]),
    // German
    ("de", &["Datei","Bearbeiten","Voreinstellung","Fenster","Hilfe","Warteschlange","Kodierung","Voreinstellungs-Browser","Überwachte Ordner","Pfadzuordnung","Format","Ausgabedatei","Status","Bereit","Aktuell wird nicht kodiert.","Name der Voreinstellung","Bildgröße","Bildrate","Voreinstellung anwenden","Überwachte Ordner automatisch kodieren","Warteschlange filtern","Voreinstellungen suchen","Oberflächensprache","Sprachen suchen","Warteschlange starten","Kodierung pausieren","Kodierung stoppen","Beenden","Quelle hinzufügen...","Hinzufügen","Ausgabeordner","System-Voreinstellungen","Benutzer-Voreinstellungen und Gruppen","Duplizieren","Importieren","Aus Warteschlange entfernen","Warteschlange leeren","Dateien durchsuchen...","Dateien suchen","Muxer","Über ChimeraCraftHD..."]),
    // Italian
    ("it", &["File","Modifica","Preset","Finestra","Aiuto","Coda","Codifica","Browser dei preset","Cartelle monitorate","Mappatura dei percorsi","Formato","File di output","Stato","Pronto","Nessuna codifica in corso.","Nome del preset","Dimensione del fotogramma","Frequenza dei fotogrammi","Applica preset","Codifica automatica delle cartelle monitorate","Filtra la coda","Cerca preset","Lingua dell'interfaccia","Cerca lingue","Avvia la coda","Pausa codifica","Interrompi codifica","Esci","Aggiungi sorgente...","Aggiungi","Cartella di output","Preset di sistema","Preset e gruppi utente","Duplica","Importa","Rimuovi dalla coda","Svuota coda","Sfoglia i file...","Cerca file","Muxer","Informazioni su ChimeraCraftHD..."]),
    // Portuguese
    ("pt", &["Arquivo","Editar","Predefinição","Janela","Ajuda","Fila","Codificação","Navegador de predefinições","Pastas monitoradas","Mapeamento de caminhos","Formato","Arquivo de saída","Status","Pronto","Nenhuma codificação no momento.","Nome da predefinição","Tamanho do quadro","Taxa de quadros","Aplicar predefinição","Codificar pastas monitoradas automaticamente","Filtrar fila","Buscar predefinições","Idioma da interface","Buscar idiomas","Iniciar fila","Pausar codificação","Parar codificação","Sair","Adicionar origem...","Adicionar","Pasta de saída","Predefinições do sistema","Predefinições e grupos do usuário","Duplicar","Importar","Remover da fila","Limpar fila","Procurar arquivos...","Buscar arquivos","Muxer","Sobre o ChimeraCraftHD..."]),
    // Dutch
    ("nl", &["Bestand","Bewerken","Preset","Venster","Help","Wachtrij","Coderen","Presetbrowser","Bewakte mappen","Padtoewijzing","Formaat","Uitvoerbestand","Status","Gereed","Momenteel wordt er niet gecodeerd.","Presetnaam","Framegrootte","Framesnelheid","Preset toepassen","Bewakte mappen automatisch coderen","Wachtrij filteren","Presets zoeken","Interfacetaal","Talen zoeken","Wachtrij starten","Coderen pauzeren","Coderen stoppen","Afsluiten","Bron toevoegen...","Toevoegen","Uitvoermap","Systeempresets","Gebruikerspresets en groepen","Dupliceren","Importeren","Verwijderen uit wachtrij","Wachtrij leegmaken","Bestanden bladeren...","Bestanden zoeken","Muxer","Over ChimeraCraftHD..."]),
    // Russian
    ("ru", &["Файл","Правка","Пресет","Окно","Справка","Очередь","Кодирование","Браузер пресетов","Отслеживаемые папки","Сопоставление путей","Формат","Выходной файл","Статус","Готово","Сейчас кодирование не выполняется.","Имя пресета","Размер кадра","Частота кадров","Применить пресет","Автоматически кодировать отслеживаемые папки","Фильтр очереди","Поиск пресетов","Язык интерфейса","Поиск языков","Запустить очередь","Пауза кодирования","Остановить кодирование","Выход","Добавить источник...","Добавить","Выходная папка","Системные пресеты","Пользовательские пресеты и группы","Дублировать","Импорт","Удалить из очереди","Очистить очередь","Обзор файлов...","Поиск файлов","Мультиплексор","О программе ChimeraCraftHD..."]),
    // Ukrainian
    ("uk", &["Файл","Редагування","Пресет","Вікно","Довідка","Черга","Кодування","Браузер пресетів","Відстежувані теки","Відображення шляхів","Формат","Вихідний файл","Статус","Готово","Зараз кодування не виконується.","Назва пресета","Розмір кадру","Частота кадрів","Застосувати пресет","Автоматично кодувати відстежувані теки","Фільтр черги","Пошук пресетів","Мова інтерфейсу","Пошук мов","Запустити чергу","Пауза кодування","Зупинити кодування","Вийти","Додати джерело...","Додати","Вихідна тека","Системні пресети","Користувацькі пресети та групи","Дублювати","Імпорт","Видалити з черги","Очистити чергу","Перегляд файлів...","Пошук файлів","Мультиплексор","Про ChimeraCraftHD..."]),
    // Polish
    ("pl", &["Plik","Edycja","Preset","Okno","Pomoc","Kolejka","Kodowanie","Przeglądarka presetów","Monitorowane foldery","Mapowanie ścieżek","Format","Plik wyjściowy","Stan","Gotowy","Obecnie nic się nie koduje.","Nazwa presetu","Rozmiar klatki","Liczba klatek","Zastosuj preset","Automatycznie koduj monitorowane foldery","Filtruj kolejkę","Szukaj presetów","Język interfejsu","Szukaj języków","Start kolejki","Wstrzymaj kodowanie","Zatrzymaj kodowanie","Wyjście","Dodaj źródło...","Dodaj","Folder wyjściowy","Presety systemowe","Presety i grupy użytkownika","Duplikuj","Importuj","Usuń z kolejki","Wyczyść kolejkę","Przeglądaj pliki...","Szukaj plików","Mikser","O ChimeraCraftHD..."]),
    // Swedish
    ("sv", &["Fil","Redigera","Förinställning","Fönster","Hjälp","Kö","Kodning","Förinställningsläsare","Bevakade mappar","Sökvägsmappning","Format","Utdatafil","Status","Klar","Ingen kodning pågår.","Förinställningens namn","Bildstorlek","Bildhastighet","Tillämpa förinställning","Koda bevakade mappar automatiskt","Filtrera kön","Sök förinställningar","Gränssnittsspråk","Sök språk","Starta kön","Pausa kodning","Stoppa kodning","Avsluta","Lägg till källa...","Lägg till","Utdatamapp","Systemförinställningar","Användarförinställningar och grupper","Duplicera","Importera","Ta bort från kön","Rensa kön","Bläddra bland filer...","Sök filer","Muxer","Om ChimeraCraftHD..."]),
    // Danish
    ("da", &["Fil","Rediger","Forudindstilling","Vindue","Hjælp","Kø","Kodning","Forudindstillingsbrowser","Overvågede mapper","Stikortlægning","Format","Outputfil","Status","Klar","Ingen kodning i gang.","Navn på forudindstilling","Billedstørrelse","Billedhastighed","Anvend forudindstilling","Kod overvågede mapper automatisk","Filtrer køen","Søg forudindstillinger","Grænsefladesprog","Søg sprog","Start køen","Sæt kodning på pause","Stop kodning","Afslut","Tilføj kilde...","Tilføj","Outputmappe","Systemforudindstillinger","Brugerforudindstillinger og grupper","Dubler","Importer","Fjern fra køen","Ryd køen","Gennemse filer...","Søg filer","Muxer","Om ChimeraCraftHD..."]),
    // Norwegian Bokmål
    ("nb", &["Fil","Rediger","Forhåndsinnstilling","Vindu","Hjelp","Kø","Koding","Forhåndsinnstillingsleser","Overvåkede mapper","Banekartlegging","Format","Utdatafil","Status","Klar","Ingen koding pågår.","Navn på forhåndsinnstilling","Bildestørrelse","Bildefrekvens","Bruk forhåndsinnstilling","Kod overvåkede mapper automatisk","Filtrer køen","Søk forhåndsinnstillinger","Grensesnittspråk","Søk språk","Start køen","Sett koding på pause","Stopp koding","Avslutt","Legg til kilde...","Legg til","Utdata-mappe","Systemforhåndsinnstillinger","Brukerforhåndsinnstillinger og grupper","Dupliser","Importer","Fjern fra køen","Tøm køen","Bla gjennom filer...","Søk filer","Muxer","Om ChimeraCraftHD..."]),
    // Finnish
    ("fi", &["Tiedosto","Muokkaa","Esiasetus","Ikkuna","Ohje","Jono","Koodaus","Esiasetusselain","Valvotut kansiot","Polkujen yhdistäminen","Muoto","Tulostiedosto","Tila","Valmis","Koodaus ei ole käynnissä.","Esiasetuksen nimi","Kuvakoko","Kuvataajuus","Käytä esiasetusta","Koodaa valvotut kansiot automaattisesti","Suodata jonoa","Hae esiasetuksia","Käyttöliittymän kieli","Hae kieliä","Aloita jono","Keskeytä koodaus","Pysäytä koodaus","Poistu","Lisää lähde...","Lisää","Tulostuskansio","Järjestelmän esiasetukset","Käyttäjän esiasetukset ja ryhmät","Kaksoinen","Tuo","Poista jonosta","Tyhjennä jono","Selaa tiedostoja...","Hae tiedostoja","Muxer","Tietoja ChimeraCraftHDista..."]),
    // Czech
    ("cs", &["Soubor","Upravit","Předvolba","Okno","Nápověda","Fronta","Kódování","Prohlížeč předvoleb","Sledované složky","Mapování cest","Formát","Výstupní soubor","Stav","Připraveno","Aktuálně neprobíhá kódování.","Název předvolby","Velikost snímku","Snímková frekvence","Použít předvolbu","Automaticky kódovat sledované složky","Filtrovat frontu","Hledat předvolby","Jazyk rozhraní","Hledat jazyky","Spustit frontu","Pozastavit kódování","Zastavit kódování","Konec","Přidat zdroj...","Přidat","Výstupní složka","Systémové předvolby","Uživatelské předvolby a skupiny","Duplikovat","Importovat","Odebrat z fronty","Vyčistit frontu","Procházet soubory...","Hledat soubory","Muxer","O ChimeraCraftHD..."]),
    // Slovak
    ("sk", &["Súbor","Upraviť","Predvoľba","Okno","Pomocník","Fronta","Kódovanie","Prehľadávač predvolieb","Sledované priečinky","Mapovanie ciest","Formát","Výstupný súbor","Stav","Hotovo","Momentálne neprebieha kódovanie.","Názov predvoľby","Veľkosť snímky","Snímková frekvencia","Použiť predvoľbu","Automaticky kódovať sledované priečinky","Filtrovať frontu","Hľadať predvoľby","Jazyk rozhrania","Hľadať jazyky","Spustiť frontu","Pozastaviť kódovanie","Zastaviť kódovanie","Koniec","Pridať zdroj...","Pridať","Výstupný priečinok","Systémové predvoľby","Používateľské predvoľby a skupiny","Duplikovať","Importovať","Odstrániť z fronty","Vymazať frontu","Prehľadávať súbory...","Hľadať súbory","Muxer","O ChimeraCraftHD..."]),
    // Hungarian
    ("hu", &["Fájl","Szerkesztés","Előbeállítás","Ablak","Súgó","Sor","Kódolás","Előbeállítás-böngésző","Figyelt mappák","Útvonal-leképezés","Formátum","Kimeneti fájl","Állapot","Kész","Jelenleg nincs kódolás.","Előbeállítás neve","Kép mérete","Képkockasebesség","Előbeállítás alkalmazása","Figyelt mappák automatikus kódolása","Sor szűrése","Előbeállítások keresése","Felület nyelve","Nyelvek keresése","Sor indítása","Kódolás szüneteltetése","Kódolás leállítása","Kilépés","Forrás hozzáadása...","Hozzáadás","Kimeneti mappa","Rendszer-előbeállítások","Felhasználói előbeállítások és csoportok","Duplikálás","Importálás","Eltávolítás a sorból","Sor ürítése","Fájlok tallózása...","Fájlok keresése","Muxer","A ChimeraCraftHD névjegye..."]),
    // Romanian
    ("ro", &["Fișier","Editare","Presetare","Fereastră","Ajutor","Coada","Codificare","Navigator de presetări","Foldere urmărite","Maparea căilor","Format","Fișier de ieșire","Stare","Gata","Nu se codifică în prezent.","Numele presetării","Dimensiunea cadrului","Rata cadrelor","Aplică presetarea","Codifică automat folderele urmărite","Filtrează coada","Caută presetări","Limba interfeței","Caută limbi","Pornește coada","Pauză la codificare","Oprește codificarea","Ieșire","Adaugă sursă...","Adaugă","Folder de ieșire","Presetări de sistem","Presetări și grupuri de utilizator","Duplică","Importă","Elimină din coadă","Golește coada","Răsfoiește fișiere...","Caută fișiere","Muxer","Despre ChimeraCraftHD..."]),
    // Bulgarian
    ("bg", &["Файл","Редактиране","Предварителна настройка","Прозорец","Помощ","Опашка","Кодиране","Браузър на предварителни настройки","Наблюдавани папки","Съответствие на пътища","Формат","Изходен файл","Статус","Готово","В момента няма кодиране.","Име на предварителната настройка","Размер на кадъра","Честота на кадрите","Приложи предварителна настройка","Автоматично кодиране на наблюдавани папки","Филтриране на опашката","Търсене на предварителни настройки","Език на интерфейса","Търсене на езици","Стартирай опашката","Пауза на кодирането","Спри кодирането","Изход","Добавяне на източник...","Добавяне","Изходна папка","Системни предварителни настройки","Потребителски предварителни настройки и групи","Дублиране","Импортиране","Премахване от опашката","Изчистване на опашката","Преглед на файлове...","Търсене на файлове","Мултиплексор","За ChimeraCraftHD..."]),
    // Croatian
    ("hr", &["Datoteka","Uredi","Unaprijed postavljena vrijednost","Prozor","Pomoć","Red čekanja","Kodiranje","Preglednik unaprijed postavljenih vrijednosti","Praćene mape","Mapiranje putanja","Format","Izlazna datoteka","Status","Spremno","Trenutno nema kodiranja.","Naziv unaprijed postavljene vrijednosti","Veličina okvira","Brzina okvira","Primijeni unaprijed postavljenu vrijednost","Automatski kodiraj praćene mape","Filtriraj red čekanja","Pretraži unaprijed postavljene vrijednosti","Jezik sučelja","Pretraži jezike","Pokreni red čekanja","Pauziraj kodiranje","Zaustavi kodiranje","Izlaz","Dodaj izvor...","Dodaj","Izlazna mapa","Sistemske unaprijed postavljene vrijednosti","Korisničke unaprijed postavljene vrijednosti i grupe","Dupliciraj","Uvezi","Ukloni iz reda čekanja","Isprazni red čekanja","Pregledaj datoteke...","Pretraži datoteke","Muxer","O ChimeraCraftHDu..."]),
    // Greek
    ("el", &["Αρχείο","Επεξεργασία","Προεπιλογή","Παράθυρο","Βοήθεια","Ουρά","Κωδικοποίηση","Περιηγητής προεπιλογών","Παρακολουθούμενοι φάκελοι","Χαρτογράφηση διαδρομών","Μορφή","Αρχείο εξόδου","Κατάσταση","Έτοιμο","Δεν γίνεται κωδικοποίηση τώρα.","Όνομα προεπιλογής","Μέγεθος καρέ","Ρυθμός καρέ","Εφαρμογή προεπιλογής","Αυτόματη κωδικοποίηση παρακολουθούμενων φακέλων","Φιλτράρισμα ουράς","Αναζήτηση προεπιλογών","Γλώσσα διεπαφής","Αναζήτηση γλωσσών","Έναρξη ουράς","Παύση κωδικοποίησης","Διακοπή κωδικοποίησης","Έξοδος","Προσθήκη πηγής...","Προσθήκη","Φάκελος εξόδου","Προεπιλογές συστήματος","Προεπιλογές και ομάδες χρήστη","Αντιγραφή","Εισαγωγή","Κατάργηση από την ουρά","Εκκαθάριση ουράς","Περιήγηση αρχείων...","Αναζήτηση αρχείων","Μίκτης","Σχετικά με το ChimeraCraftHD..."]),
    // Turkish
    ("tr", &["Dosya","Düzenle","Hazır ayar","Pencere","Yardım","Kuyruk","Kodlama","Hazır ayar gezgini","İzlenen klasörler","Yol eşleme","Biçim","Çıkış dosyası","Durum","Hazır","Şu anda kodlama yapılmıyor.","Hazır ayar adı","Kare boyutu","Kare hızı","Hazır ayarı uygula","İzlenen klasörleri otomatik kodla","Kuyruğu filtrele","Hazır ayarları ara","Arayüz dili","Dilleri ara","Kuyruğu başlat","Kodlamayı duraklat","Kodlamayı durdur","Çıkış","Kaynak ekle...","Ekle","Çıkış klasörü","Sistem hazır ayarları","Kullanıcı hazır ayarları ve grupları","Çoğalt","İçe aktar","Kuyruktan kaldır","Kuyruğu temizle","Dosyalara göz at...","Dosyaları ara","Muxer","ChimeraCraftHD hakkında..."]),
    // Arabic
    ("ar", &["ملف","تحرير","إعداد مسبق","نافذة","مساعدة","قائمة الانتظار","ترميز","متصفح الإعدادات المسبقة","المجلدات المراقبة","رسم خرائط المسارات","تنسيق","ملف الإخراج","الحالة","جاهز","لا يوجد ترميز حاليًا.","اسم الإعداد المسبق","حجم الإطار","معدل الإطارات","تطبيق الإعداد المسبق","ترميز المجلدات المراقبة تلقائيًا","تصفية قائمة الانتظار","البحث في الإعدادات المسبقة","لغة الواجهة","البحث عن اللغات","بدء قائمة الانتظار","إيقاف الترميز مؤقتًا","إيقاف الترميز","خروج","إضافة مصدر...","إضافة","مجلد الإخراج","إعدادات النظام المسبقة","إعدادات المستخدم المسبقة ومجموعاتها","تكرار","استيراد","إزالة من قائمة الانتظار","مسح قائمة الانتظار","استعراض الملفات...","البحث عن ملفات","مازج","حول ChimeraCraftHD..."]),
    // Persian
    ("fa", &["پرونده","ویرایش","پیش‌تنظیم","پنجره","راهنما","صف","کدگذاری","مرورگر پیش‌تنظیم‌ها","پوشه‌های دیده‌بانی‌شده","نگاشت مسیرها","قالب","پرونده خروجی","وضعیت","آماده","در حال حاضر کدگذاری انجام نمی‌شود.","نام پیش‌تنظیم","اندازه قاب","نرخ قاب","اعمال پیش‌تنظیم","کدگذاری خودکار پوشه‌های دیده‌بانی‌شده","پالایش صف","جستجوی پیش‌تنظیم‌ها","زبان رابط کاربری","جستجوی زبان‌ها","شروع صف","توقف موقت کدگذاری","توقف کدگذاری","خروج","افزودن منبع...","افزودن","پوشه خروجی","پیش‌تنظیم‌های سامانه","پیش‌تنظیم‌ها و گروه‌های کاربر","تکثیر","درون‌ریزی","حذف از صف","پاک‌کردن صف","مرور پرونده‌ها...","جستجوی پرونده‌ها","مخلوط‌کن","درباره ChimeraCraftHD..."]),
    // Hebrew
    ("he", &["קובץ","עריכה","הגדרה מראש","חלון","עזרה","תור","קידוד","דפדפן הגדרות מראש","תיקיות במעקב","מיפוי נתיבים","תבנית","קובץ פלט","מצב","מוכן","לא מתבצע קידוד כעת.","שם ההגדרה המראש","גודל מסגרת","קצב מסגרות","החל הגדרה מראש","קדד תיקיות במעקב באופן אוטומטי","סינון התור","חיפוש הגדרות מראש","שפת ממשק","חיפוש שפות","התחל תור","השהה קידוד","עצור קידוד","יציאה","הוסף מקור...","הוסף","תיקיית פלט","הגדרות מערכת מראש","הגדרות משתמש מראש וקבוצות","שכפל","ייבוא","הסר מהתור","נקה תור","עיין בקבצים...","חיפוש קבצים","מיקסר","אודות ChimeraCraftHD..."]),
    // Hindi
    ("hi", &["फ़ाइल","संपादित करें","प्रीसेट","विंडो","सहायता","कतार","एन्कोडिंग","प्रीसेट ब्राउज़र","देखे गए फ़ोल्डर","पथ मैपिंग","प्रारूप","आउटपुट फ़ाइल","स्थिति","तैयार","वर्तमान में कोई एन्कोडिंग नहीं हो रही है।","प्रीसेट का नाम","फ़्रेम आकार","फ़्रेम दर","प्रीसेट लागू करें","देखे गए फ़ोल्डर अपने आप एन्कोड करें","कतार फ़िल्टर करें","प्रीसेट खोजें","इंटरफ़ेस भाषा","भाषाएँ खोजें","कतार शुरू करें","एन्कोडिंग रोकें","एन्कोडिंग बंद करें","बाहर निकलें","स्रोत जोड़ें...","जोड़ें","आउटपुट फ़ोल्डर","सिस्टम प्रीसेट","उपयोगकर्ता प्रीसेट और समूह","डुप्लिकेट करें","आयात करें","कतार से हटाएँ","कतार साफ़ करें","फ़ाइलें ब्राउज़ करें...","फ़ाइलें खोजें","मिक्सर","ChimeraCraftHD के बारे में..."]),
    // Bengali
    ("bn", &["ফাইল","সম্পাদনা","প্রিসেট","উইন্ডো","সহায়তা","সারি","এনকোডিং","প্রিসেট ব্রাউজার","নজরদারি করা ফোল্ডার","পাথ ম্যাপিং","ফরম্যাট","আউটপুট ফাইল","অবস্থা","প্রস্তুত","বর্তমানে কোনো এনকোডিং নেই।","প্রিসেটের নাম","ফ্রেমের আকার","ফ্রেম রেট","প্রিসেট প্রয়োগ করুন","নজরদারি করা ফোল্ডার স্বয়ংক্রিয়ভাবে এনকোড করুন","সারি ফিল্টার করুন","প্রিসেট খুঁজুন","ইন্টারফেসের ভাষা","ভাষা খুঁজুন","সারি শুরু করুন","এনকোডিং বিরতি দিন","এনকোডিং বন্ধ করুন","প্রস্থান","সূত্র যোগ করুন...","যোগ করুন","আউটপুট ফোল্ডার","সিস্টেম প্রিসেট","ব্যবহারকারীর প্রিসেট ও গ্রুপ","ডুপ্লিকেট","আমদানি","সারি থেকে সরান","সারি পরিষ্কার করুন","ফাইল ব্রাউজ করুন...","ফাইল খুঁজুন","মিক্সার","ChimeraCraftHD সম্পর্কে..."]),
    // Urdu
    ("ur", &["فائل","ترمیم","پری سیٹ","ونڈو","مدد","قطار","انکوڈنگ","پری سیٹ براؤزر","نگرانی والے فولڈرز","پاتھ میپنگ","فارمیٹ","آؤٹ پُٹ فائل","حالت","تیار","فی الحال کوئی انکوڈنگ نہیں ہو رہی۔","پری سیٹ کا نام","فریم سائز","فریم ریٹ","پری سیٹ لاگو کریں","نگرانی والے فولڈرز خودکار انکوڈ کریں","قطار فلٹر کریں","پری سیٹس تلاش کریں","انٹرفیس زبان","زبانیں تلاش کریں","قطار شروع کریں","انکوڈنگ روکیں","انکوڈنگ بند کریں","باہر نکلیں","ماخذ شامل کریں...","شامل کریں","آؤٹ پُٹ فولڈر","سسٹم پری سیٹس","صارف پری سیٹس اور گروپس","نقل بنائیں","درآمد","قطار سے ہٹائیں","قطار صاف کریں","فائلیں براؤز کریں...","فائلیں تلاش کریں","مکسر","ChimeraCraftHD کے بارے میں..."]),
    // Indonesian
    ("id", &["Berkas","Sunting","Prasetel","Jendela","Bantuan","Antrean","Penyandian","Penjelajah prasetel","Folder terpantau","Pemetaan jalur","Format","Berkas keluaran","Status","Siap","Saat ini tidak ada penyandian.","Nama prasetel","Ukuran bingkai","Kecepatan bingkai","Terapkan prasetel","Sandikan folder terpantau secara otomatis","Saring antrean","Cari prasetel","Bahasa antarmuka","Cari bahasa","Mulai antrean","Jeda penyandian","Hentikan penyandian","Keluar","Tambah sumber...","Tambah","Folder keluaran","Prasetel sistem","Prasetel dan grup pengguna","Duplikat","Impor","Hapus dari antrean","Bersihkan antrean","Jelajahi berkas...","Cari berkas","Muxer","Tentang ChimeraCraftHD..."]),
    // Vietnamese
    ("vi", &["Tập tin","Chỉnh sửa","Cài đặt sẵn","Cửa sổ","Trợ giúp","Hàng đợi","Mã hóa","Trình duyệt cài đặt sẵn","Thư mục theo dõi","Ánh xạ đường dẫn","Định dạng","Tập tin đầu ra","Trạng thái","Sẵn sàng","Hiện không mã hóa.","Tên cài đặt sẵn","Kích thước khung hình","Tốc độ khung hình","Áp dụng cài đặt sẵn","Tự động mã hóa thư mục theo dõi","Lọc hàng đợi","Tìm cài đặt sẵn","Ngôn ngữ giao diện","Tìm ngôn ngữ","Bắt đầu hàng đợi","Tạm dừng mã hóa","Dừng mã hóa","Thoát","Thêm nguồn...","Thêm","Thư mục đầu ra","Cài đặt sẵn hệ thống","Cài đặt sẵn và nhóm người dùng","Sao chép","Nhập","Xóa khỏi hàng đợi","Xóa hàng đợi","Duyệt tập tin...","Tìm tập tin","Bộ trộn","Giới thiệu ChimeraCraftHD..."]),
    // Thai
    ("th", &["ไฟล์","แก้ไข","ค่าตั้งล่วงหน้า","หน้าต่าง","วิธีใช้","คิว","การเข้ารหัส","ตัวท่องดูค่าตั้งล่วงหน้า","โฟลเดอร์ที่เฝ้าดู","การจับคู่พาธ","รูปแบบ","ไฟล์ผลลัพธ์","สถานะ","พร้อม","ขณะนี้ไม่ได้เข้ารหัส","ชื่อค่าตั้งล่วงหน้า","ขนาดเฟรม","อัตราเฟรม","ใช้ค่าตั้งล่วงหน้า","เข้ารหัสโฟลเดอร์ที่เฝ้าดูอัตโนมัติ","กรองคิว","ค้นหาค่าตั้งล่วงหน้า","ภาษาอินเทอร์เฟซ","ค้นหาภาษา","เริ่มคิว","หยุดเข้ารหัสชั่วคราว","หยุดเข้ารหัส","ออก","เพิ่มแหล่งที่มา...","เพิ่ม","โฟลเดอร์ผลลัพธ์","ค่าตั้งล่วงหน้าของระบบ","ค่าตั้งล่วงหน้าและกลุ่มผู้ใช้","ทำซ้ำ","นำเข้า","นำออกจากคิว","ล้างคิว","เรียกดูไฟล์...","ค้นหาไฟล์","มิกเซอร์","เกี่ยวกับ ChimeraCraftHD..."]),
    // Japanese
    ("ja", &["ファイル","編集","プリセット","ウィンドウ","ヘルプ","キュー","エンコード","プリセットブラウザ","監視フォルダ","パス対応付け","形式","出力ファイル","状態","準備完了","現在エンコードしていません。","プリセット名","フレームサイズ","フレームレート","プリセットを適用","監視フォルダを自動エンコード","キューをフィルター","プリセットを検索","インターフェース言語","言語を検索","キューを開始","エンコードを一時停止","エンコードを停止","終了","ソースを追加...","追加","出力フォルダ","システムプリセット","ユーザープリセットとグループ","複製","インポート","キューから削除","キューをクリア","ファイルを参照...","ファイルを検索","ミキサー","ChimeraCraftHD について..."]),
    // Korean
    ("ko", &["파일","편집","프리셋","창","도움말","대기열","인코딩","프리셋 브라우저","감시 폴더","경로 매핑","형식","출력 파일","상태","준비됨","현재 인코딩 중이 아닙니다.","프리셋 이름","프레임 크기","프레임 속도","프리셋 적용","감시 폴더 자동 인코딩","대기열 필터","프리셋 검색","인터페이스 언어","언어 검색","대기열 시작","인코딩 일시 중지","인코딩 중지","종료","소스 추가...","추가","출력 폴더","시스템 프리셋","사용자 프리셋 및 그룹","복제","가져오기","대기열에서 제거","대기열 지우기","파일 찾아보기...","파일 검색","믹서","ChimeraCraftHD 정보..."]),
    // Chinese (Simplified)
    ("zh", &["文件","编辑","预设","窗口","帮助","队列","编码","预设浏览器","监视文件夹","路径映射","格式","输出文件","状态","就绪","当前未在编码。","预设名称","帧尺寸","帧率","应用预设","自动编码监视文件夹","筛选队列","搜索预设","界面语言","搜索语言","启动队列","暂停编码","停止编码","退出","添加源...","添加","输出文件夹","系统预设","用户预设和组","复制","导入","从队列移除","清空队列","浏览文件...","搜索文件","混流器","关于 ChimeraCraftHD..."]),
    // Swahili
    ("sw", &["Faili","Hariri","Iliyowekwa awali","Dirisha","Msaada","Foleni","Usimbaji","Kivinjari cha iliyowekwa awali","Folda zilizofuatiliwa","Uchoraji wa njia","Umbizo","Faili ya towe","Hali","Tayari","Hakuna usimbaji kwa sasa.","Jina la iliyowekwa awali","Ukubwa wa fremu","Kiwango cha fremu","Tumia iliyowekwa awali","Simba kiotomatiki folda zilizofuatiliwa","Chuja foleni","Tafuta iliyowekwa awali","Lugha ya kiolesura","Tafuta lugha","Anzisha foleni","Sitisha usimbaji","Simamisha usimbaji","Toka","Ongeza chanzo...","Ongeza","Folda ya towe","Iliyowekwa awali ya mfumo","Iliyowekwa awali ya mtumiaji na vikundi","Nakili","Ingiza","Ondoa kwenye foleni","Futa foleni","Vinjari faili...","Tafuta faili","Muxer","Kuhusu ChimeraCraftHD..."]),
    // Afrikaans
    ("af", &["Lêer","Redigeer","Voorinstelling","Venster","Hulp","Waglys","Kodering","Voorinstellingblaaier","Dopgehoude vouers","Padkartering","Formaat","Uitvoerlêer","Status","Gereed","Geen kodering tans nie.","Naam van voorinstelling","Raamgrootte","Raamtempo","Pas voorinstelling toe","Kodeer dopgehoude vouers outomaties","Filter waglys","Soek voorinstellings","Koppelvlakstaal","Soek tale","Begin waglys","Poeskeer kodering","Stop kodering","Einde","Voeg bron by...","Voeg by","Uitvoervouer","Stelselvoorinstellings","Gebruikersvoorinstellings en groepe","Dupliseer","Voer in","Verwyder uit waglys","Maak waglys skoon","Blaai lêers...","Soek lêers","Muxer","Oor ChimeraCraftHD..."]),
    // ---- partial translations: first keys (menus, panels, headers) ----
    ("sr", &["Датотека","Уреди","Подешавање","Прозор","Помоћ","Ред","Кодирање","Прегледач подешавања","Праћене фасцикле","Мапирање путања","Формат","Излазна датотека","Статус","Спремно",""]),
    ("sl", &["Datoteka","Uredi","Prednastavitev","Okno","Pomoč","Čakalna vrsta","Kodiranje","Brskalnik prednastavitev","Nadzirane mape","Preslikava poti","Oblika","Izhodna datoteka","Stanje","Pripravljeno","Trenutno ni kodiranja.",""]),
    ("et", &["Fail","Redigeeri","Eelseadistus","Aken","Abi","Järjekord","Kodeerimine","Eelseadistuste sirvik","Valvatavad kaustad","Tee kaardistamine","Vorming","Väljundfail","Olek","Valmis","Praegu ei kodeerita.",""]),
    ("lv", &["Fails","Rediģēt","Iepriekšnoteiktais","Logs","Palīdzība","Rinda","Kodēšana","Iepriekšnoteikto pārlūks","Uzraudzītās mapes","Ceļa kartēšana","Formāts","Izvades fails","Statuss","Gatavs","Pašlaik netiek kodēts.",""]),
    ("lt", &["Failas","Redaguoti","Išankstinis nustatymas","Langas","Žinynas","Eilė","Kodinavimas","Išankstinių nustatymų naršyklė","Stebimi aplankai","Kelio susiejimas","Formatas","Išvesties failas","Būsena","Paruošta","Šiuo metu nevykdomas kodavimas.",""]),
    ("ms", &["Fail","Edit","Pratetap","Tetingkap","Bantuan","Barisan","Pengekodan","Pelayar pratetap","Folder pantau","Pemetaan laluan","Format","Fail output","Status","Sedia","Tiada pengekodan sekarang.",""]),
    ("ht", &["Fichye","Modifye","Prezè","Fenèt","Èd","Ke","Kodaj","Navigatè prezè","Dosye siveye","Kat chemen","Fòma","Fichye sòti","Estati","Pare","Pa gen kodaj kounye a.",""]),
    ("ca", &["Fitxer","Edita","Predefinició","Finestra","Ajuda","Cua","Codificació","Navegador de predefinicions","Carpetes vigilades","Assignació de camins","Format","Fitxer de sortida","Estat","A punt","Actualment no s'està codificant.",""]),
    ("cy", &["Ffeil","Golygu","Rhagosodiad","Ffenestr","Cymorth","Ciw","Amgodio","Poriwr rhagosodiadau","Ffolderi gwylio","Mapio llwybrau","Fformat","Ffeil allbwn","Statws","Yn barod","Nid oes amgodio ar hyn o bryd.",""]),
    ("ga", &["Comhad","Cuir in eagar","Réamhshocrú","Fuinneog","Cabhair","Scuaine","Ionchódú","Brabhsálaí réamhshocruithe","Fillteáin fhaire","Mapáil conairí","Formáid","Comhad aschuir","Stádas","Réidh","Níl ionchódú ar siúl faoi láthair.",""]),
    ("sq", &["Skedar","Redakto","Paravendosje","Dritare","Ndihmë","Radha","Kodimi","Shfletuesi i paravendosjeve","Dosjet e monitoruara","Harta e shtigjeve","Formati","Skedari i daljes","Statusi","Gati","Aktualisht nuk po kodon.",""]),
    ("mk", &["Датотека","Уреди","Претходно поставување","Прозорец","Помош","Редот","Кодирање","Прелистувач на претходни поставки","Надгледувани папки","Мапирање на патеки","Формат","Излезна датотека","Статус","Подготвено","Моментално не се кодира.",""]),
    ("az", &["Fayl","Redaktə et","Öncədən təyinat","Pəncərə","Kömək","Növbə","Kodlaşdırma","Öncədən təyinatlara baxış","İzlənən qovluqlar","Yol xəritələşdirmə","Format","Çıxış faylı","Status","Hazır","Hazırda kodlaşdırma yoxdur.",""]),
    ("kk", &["Файл","Өңдеу","Алдын ала орнату","Терезе","Анықтама","Кезек","Кодтау","Алдын ала орнатулар шолғышы","Бақыланатын бумалар","Жолды карталау","Пішім","Шығу файлы","Күйі","Дайын","Қазір кодтау жоқ.",""]),
    ("uz", &["Fayl","Tahrirlash","Avvaldan belgilash","Oyna","Yordam","Navbat","Kodlash","Avvaldan belgilashlar brauzeri","Kuzatiladigan papkalar","Yoʻl xaritasi","Format","Chiqish fayli","Holat","Tayyor","Hozirda kodlash yoʻq.",""]),
    ("ka", &["ფაილი","რედაქტირება","წინასწარი პარამეტრი","ფანჯარა","დახმარება","რიგი","კოდირება","წინასწარი პარამეტრების ბრაუზერი","მონიტორინგის საქაღალდეები","ბილიკის რუკა","ფორმატი","გამოტანის ფაილი","სტატუსი","მზადაა","ამჟამად კოდირება არ მიმდინარეობს.",""]),
    ("hy", &["Ֆայլ","Խմբագրել","Նախադրվածք","Պատուհան","Օգնություն","Հերթ","Կոդավորում","Նախադրվածքների դիտարկիչ","Դիտվող թղթապանակներ","Ուղու քարտեզագրում","Ձևաչափ","Ելքային ֆայլ","Կարգավիճակ","Պատրաստ է","Այժմ կոդավորում չի ընթանում։",""]),
    ("am", &["ፋይል","አርትዕ","ቅድመ-ተግባር","መስኮት","እርዳታ","ወረፋ","መፃፍታዊ ማድረግ","የቅድመ-ተግባራት ደብዳቤ","የሚታዩ አቃፊዎች","የመንገድ ካርታ","ቅርጸት","የውጤት ፋይል","ሁኔታ","ዝግጁ","አሁን ምንም መፃፍታዊ ማድረግ የለም።",""]),
    ("ha", &["Fail","Gyara","Saita","Tagar","Taimako","Jerin gwai","Lambar sirri","Mai bincike saita","Manyan kallo","Taswirar hanya","Tsari","Fayil ɗin fitarwa","Matsayi","Shirye","Babu ɓoyewa a yanzu.",""]),
    ("ig", &["Faịlụ","Dezie","Ntọala","Mbido","Enyemaka","Ahịrị","Koodu","Ihe nchọgharị ntọala","Folda a na-eleba anya","Maapụ ụzọ","Usoro","Faịlụ ọpụpụ","Ọnọdụ","Dịrị","Ọ dịghị koodu ugbu a.",""]),
    ("yo", &["Fáìlì","Ṣàtúnkọ","Èto àkọ́kọ́","Fèrèsé","Ìrànlọ́wọ́","Ìtòlẹ̀","Ìfọ́kọ́","Ayẹwo èto","Fóládà tí a ń wo","Máàpù ọ̀nà","Ọ̀nà","Fáìlì tí ó jáde","Ipò","Ó ti ṣetán","Kò sí ìfọ́kọ́ ní báyìí.",""]),
    ("zu", &["Ifayela","Hlela","Isethingi","Iwindi","Usizo","Umugqa","Ikhodi","Isiphequluli sezethingi","Amafolda agadiwe","Imephu yendlela","Ifomethi","Ifayela lokuphumayo","Isimo","Ilungele","Ayikho ikhodi manje.",""]),
    ("tl", &["File","I-edit","Preset","Window","Tulong","Pila","Encoding","Browser ng preset","Mga folder na binabantayan","Pagmamapa ng landas","Format","File ng output","Status","Handa","Hindi nag-e-encode ngayon.",""]),
    ("ku", &["Pel","Biguherîne","Pêşdibijark","Pace","Alîkarî","Rêz","Kodkirin","Geroka pêşdibijarkan","Peldankên çavdêrîkirî","Nexşeya rê","Format","Pelê derketinê","Rewş","Amade ye","Niha kodkirin tune ye.",""]),
    ("ta", &["கோப்பு","திருத்து","முன்னமைவு","சாளரம்","உதவி","வரிசை","குறியாக்கம்","முன்னமைவு உலாவி","கண்காணிக்கப்படும் கோப்புறைகள்","பாதை வரைபடம்","வடிவம்","வெளியீட்டுக் கோப்பு","நிலை","தயார்","தற்போது குறியாக்கம் இல்லை.",""]),
    ("te", &["ఫైల్","సవరించండి","ప్రీసెట్","విండో","సహాయం","క్యూ","ఎన్‌కోడింగ్","ప్రీసెట్ బ్రౌజర్","పర్యవేక్షించబడిన ఫోల్డర్‌లు","పాత్ మ్యాపింగ్","ఆకృతి","అవుట్‌పుట్ ఫైల్","స్థితి","సిద్ధం","ప్రస్తుతం ఎన్‌కోడింగ్ లేదు.",""]),
    ("ml", &["ഫയൽ","എഡിറ്റ് ചെയ്യുക","പ്രീസെറ്റ്","വിൻഡോ","സഹായം","ക്യൂ","എൻകോഡിംഗ്","പ്രീസെറ്റ് ബ്രൗസർ","നിരീക്ഷിക്കുന്ന ഫോൾഡറുകൾ","പാത്ത് മാപ്പിംഗ്","ഫോർമാറ്റ്","ഔട്ട്പുട്ട് ഫയൽ","നില","തയ്യാറാണ്","നിലവിൽ എൻകോഡിംഗ് ഇല്ല.",""]),
    ("ne", &["फाइल","सम्पादन गर्नुहोस्","प्रिसेट","विन्डो","मद्दत","कतार","इन्कोडिङ","प्रिसेट ब्राउजर","हेरिएका फोल्डरहरू","बाटो नक्सा","ढाँचा","आउटपुट फाइल","स्थिति","तयार","हाल कुनै इन्कोडिङ छैन।",""]),
    ("ps", &["دوتنۍ","سمون","پری سیټ","پنجره","مرسته","قطار","انکوډینګ","پري سیټ براؤزر","څارل شوي فولډرونه","د لارې نقشه","بڼه","د محصول دوتنۍ","حالت","چمتو","اوس مهال انکوډینګ نشته.",""]),
    ("si", &["ගොනුව","සංස්කරණය","පෙර සැකසුම","කවුළුව","උදව්","පෝලිම","කේතනය","පෙර සැකසුම් බ්‍රවුසරය","නිරීක්ෂිත ෆෝල්ඩර","මාර්ග සිතියම","ආකෘතිය","ප්‍රතිදානය ගොනුව","තත්ත්වය","සූදානම්","දැනට කේතනයක් නැත.",""]),
    ("km", &["ឯកសារ","កែសម្រួល","ការកំណត់ជាមុន","បង្អួច","ជំនួយ","ជួរ","ការអ៊ិនកូដ","កម្មវិធីរុករកការកំណត់ជាមុន","ថតដែលតាមដាន","ការធ្វើផែនទីផ្លូវ","ទម្រង់","ឯកសារលទ្ធផល","ស្ថានភាព","រួចរាល់","គ្មានការអ៊ិនកូដទេនាពេលនេះ។",""]),
    ("lo", &["ໄຟລ໌","ແກ້ໄຂ","ຄ່າຕັ້ງລ່ວງໜ້າ","ປ່ອງຢ້ຽມ","ຊ່ວຍເຫຼືອ","ຄິວ","ການເຂົ້າລະຫັດ","ຕົວທ່ອງເວັບຄ່າຕັ້ງລ່ວງໜ້າ","ໂຟນເດີທີ່ຖືກເຝົ້າຕິດຕາມ","ການສ້າງແຜນທີ່ເສັ້ນທາງ","ຮູບແບບ","ໄຟລ໌ຜົນລັບ","ສະຖານະ","ພ້ອມ","ຕອນນີ້ບໍ່ມີການເຂົ້າລະຫັດ.",""]),
    ("my", &["ဖိုင်","တည်းဖြတ်ပါ","ကြိုတင်သတ်မှတ်ချက်","ဝင်းဒိုး","အကူအညီ","တန်းစီ","ကုဒ်သွင်းခြင်း","ကြိုတင်သတ်မှတ်ချက် ဘရောက်ဆာ","စောင့်ကြည့်ဖိုင်တွဲများ","လမ်းကြောင်းမြေပုံ","ပုံစံ","အထွက်ဖိုင်","အခြေအနေ","အဆင်သင့်","ယခုလောလောဆယ် ကုဒ်သွင်းခြင်းမရှိပါ။",""]),
    ("mn", &["Файл","Засах","Угтвар тохиргоо","Цонх","Тусламж","Дараалал","Кодлолт","Угтвар тохиргооны хөтөч","Хянадаг хавтаснууд","Замын зураг","Формат","Гаралтын файл","Төлөв","Бэлэн","Одоогоор кодлолт хийгдэхгүй байна.",""]),
    ("eu", &["Fitxategi","Editatu","Aurrezarpena","Leiho","Laguntza","Ilara","Kodeketa","Aurrezarpen nabigatzailea","Begiratutako karpetak","Bideen mapa","Formatua","Irteerako fitxategi","Egoera","Prest","Une honetan ez dago kodeketarik.",""]),
    ("gl", &["Ficheiro","Editar","Predefinición","Ventá","Axuda","Cola","Codificación","Explorador de predefinicións","Cartafoles vixiados","Asignación de rutas","Formato","Ficheiro de saída","Estado","Listo","Non se está codificando actualmente.",""]),
    ("bs", &["Datoteka","Uredi","Zadano podešavanje","Prozor","Pomoć","Red","Kodiranje","Pregledač zadanih podešavanja","Nadgledane mape","Mapiranje putanja","Format","Izlazna datoteka","Status","Spremno","Trenutno nema kodiranja.",""]),
    ("xh", &["Ifayile","Hlela","Usiseko","Iwindow","Uncedo","Umingcele","Ikhowudi","Isikhangeli se-preset","Iifolda ezijongwayo","Imephu yendlela","Ifomethi","Ifayile yemveliso","Imo","Ilungele","Akukho khowudi ngoku.",""]),
];

/// Translate an English UI string into `lang_code`. Unknown languages and
/// missing entries fall back to the English string unchanged.
pub fn tr(lang_code: &str, en: &'static str) -> &'static str {
    if lang_code == "en" || lang_code.is_empty() {
        return en;
    }
    let Some(idx) = KEYS.iter().position(|k| *k == en) else {
        return en;
    };
    if let Some((_, arr)) = DICTS.iter().find(|(c, _)| *c == lang_code) {
        if let Some(s) = arr.get(idx) {
            if !s.is_empty() {
                return s;
            }
        }
    }
    en
}

/// Translate a preset-group / status name shown in the panels (known names
/// go through the table; everything else is shown as-is).
pub fn translate_name(lang_code: &str, name: &str) -> String {
    match name {
        "System Presets" => tr(lang_code, "System Presets").to_string(),
        "User Presets & Groups" => tr(lang_code, "User Presets & Groups").to_string(),
        "Ready" => tr(lang_code, "Ready").to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_cover_iso_set() {
        assert!(LANGUAGES.len() >= 180, "{}", LANGUAGES.len());
        assert!(LANGUAGES.iter().any(|l| l.code == "en"));
        assert!(LANGUAGES.iter().any(|l| l.code == "zh"));
    }

    #[test]
    fn translation_falls_back_to_english() {
        assert_eq!(tr("en", "Queue"), "Queue");
        assert_eq!(tr("xx", "Queue"), "Queue");
        assert_eq!(tr("es", "Queue"), "Cola");
        assert_eq!(tr("de", "Not currently encoding."), "Aktuell wird nicht kodiert.");
        assert_ne!(tr("ja", "Preset Browser"), "Preset Browser");
    }
}
