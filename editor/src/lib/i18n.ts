// Texts of the window: German here, English in i18n.en.ts.
import type { Action } from "./doc";
import { EN, WORDS } from "./i18n.en";

export type Language = "de" | "en";
let lang: Language = "en";
let changed: (l: Language) => void = () => {};
export const language = () => lang;
export const onLanguage = (f: (l: Language) => void) => void (changed = f);
export function setLanguage(l: Language) {
  if (l === lang) return;
  lang = l;
  changed(l);
}

export const T: Record<string, string> = {
    pageFull: "Auf dieser Seite ist keine Taste frei.", save: "Speichern", discard: "Verwerfen", unsaved: "Ungespeicherte Änderungen",
    reload: "Neu laden (meine Änderungen verwerfen)", overwrite: "Meine speichern (überschreiben)",
    externalEdit: "profile.json wurde anderswo geändert, während du ungespeicherte Änderungen hast.",
    closeAsk: "Es gibt ungespeicherte Änderungen.", closeSave: "Speichern und schließen", closeDiscard: "Ohne Speichern schließen",
    saveFirstTest: "Erst speichern: Der Test drückt die gespeicherte Taste.", saveFirstDone: "Erst die Änderungen an den Tasten speichern oder verwerfen.",
    shown: "Anzeige", shownIcon: "Icon (eigenes Bild)",
    drawnHint: "Icon und Titel dieser Taste zeichnet deckd selbst, mit dem aktuellen Wert.", addAction: "Aktion hinzufügen", findAction: "Aktion suchen …", noAction: "Keine Aktion gefunden.",
    actions: "Aktionen", actionsHint: "Aktion anklicken oder auf eine leere Taste ziehen.", keyTitle: "Taste {0}", action: "Aktion",
    pluginSettings: "Einstellungen des Plugins", saveFirstPlugin: "Erst speichern: Die Einstellungen eines Plugins gehören zur gespeicherten Taste.", pluginOff: "Das Plugin dieser Taste ist ausgeschaltet.", pluginNoPage: "Dieses Plugin hat für die Taste keine Einstellungen.", pluginStopped: "Das Plugin läuft gerade nicht.", pluginNoDeck: "Plugins laufen nur, wenn das Deck angesteckt ist.",
    unknownAction: "deckd kann diese Aktion nicht ausführen. Titel und Icon lassen sich ändern; ihre Einstellungen bleiben, wie sie sind.",
    title2: "Titel", showTitle: "Titel anzeigen", align: "Position", alignTop: "oben", alignMiddle: "Mitte", alignBottom: "unten", size: "Größe", colour: "Farbe",
    icon: "Icon", iconState: "Zustand {0}", edit: "Bearbeiten", add: "Hinzufügen", addFile: "Datei (Bild, ZIP, Pack) …", addFolder: "Ordner …", remove: "Entfernen", openFolder: "Ordner öffnen", targetPage: "Öffnet Seite",
    browse: "Durchsuchen …", record: "Aufnehmen", recording: "Tasten drücken …", recordHint: "Manche Kombinationen behält Windows für sich: diese eintippen.", notSet: "(nicht gesetzt)", secretSet: "gespeichert (verschlüsselt); neuer Text ersetzt es, leer löscht es",
    listError_obs: "OBS ist nicht erreichbar: Wert eintippen oder OBS starten.", listError_discord: "Discord ist nicht verbunden: ID eintippen oder Discord starten.", listError_audio: "Die Audiogeräte lassen sich nicht lesen.",
    group_pages: "Seiten", group_system: "System", group_sound: "Sound", group_audio: "Audio", group_obs: "OBS", group_discord: "Discord", group_monitor: "Widgets", group_voice: "Voicechanger", group_claude: "Claude Code",
    keyUsed: "Nur auf eine leere Taste – diese zuerst löschen (Entf).", testKey: "Test: Taste drücken", library: "Bibliothek", kind_ulanzi: "Ulanzi", kind_folder: "Ordner", morePacks: "Weitere Icon-Packs", repoLabel: "GitHub-Adresse", repoGo: "Von GitHub laden", repoLoading: "Wird geladen: {0} MB", imported: "Hinzugefügt – in der Bibliothek ausgewählt.", stores: "Packs finden (öffnet den Browser):", licenceHint: "Beachte die Lizenz des jeweiligen Pakets.", hidePack: "Ausblenden", showPack: "Einblenden", hiddenPack: "Ausgeblendet: {0}", unlinkFolder: "Ordner entfernen", reallyUnlink: "Verknüpfung entfernen? Die Dateien bleiben.", dragHint: "Anklicken oder auf einen Zustand oben ziehen.", download: "Download", source: "Quelle", allSources: "Alle", loaded: "geladen", onlineMark: "online", symbolColour: "Symbolfarbe", background: "Hintergrund", unreachable: "Nicht erreichbar: {0}", noPreviews: "Vorschau nicht ladbar. Quelle neu wählen zum Wiederholen.", typeToSearch: "Mindestens 2 Zeichen tippen, um alle Quellen zu durchsuchen.", nothingFound: "Keine Icons gefunden.", downloadGo: "Herunterladen", preparing: "Liste wird geholt …", deleteSet: "Paket löschen", reallyDelete: "Wirklich löschen?", downloadFailed: "Download fehlgeschlagen: {0}", downloadHint: "Heruntergeladene Pakete funktionieren ohne Internet. Der Download läuft, solange dieses Fenster offen ist. Marken-Logos (Simple Icons) bleiben Marken ihrer Inhaber.", search: "Suchen", close: "Schließen",
    tabKeys: "Tasten", pages: "Seiten", addPage: "+ Seite", newPage: "Neue Seite", backKey: "Zurück", pageName: "Seitenname", appAdd: "Load with App", appRemove: "Entfernen", appNone: "Starte erst die App, dann taucht sie hier auf.",     deletePage: "Seite löschen …", deletePageAsk: "Seite wirklich löschen? Die Ordnertasten, die sie öffnen, verschwinden mit.", delete: "Löschen", pressTap: "Drücken", pressDouble: "Doppelt", pressLong: "Halten", noExtra: "Keine Aktion",
    undo: "Rückgängig", redo: "Wiederholen", saving: "Speichert …", saved: "Gespeichert ✓", emptyKey: "Leere Taste",
    changedElsewhere: "profile.json wurde anderswo geändert – der neue Inhalt wird angezeigt.",
    arrange: "Anordnen", zoomIn: "Vergrößern", zoomOut: "Verkleinern", zoomAll: "Alles zeigen", startTag: "Start",
    unlink: "Verbindung lösen", linkUsed: "Die Taste ist schon belegt. Nimm eine freie oder eine Ordnertaste.", linkNoBack: "Verbunden. „{0}“ ist voll, eine Zurück-Taste passt nicht mehr drauf.",
    canvasHint: "Zieh eine Taste auf eine Seite, um beide zu verbinden. Die Punkte einer Linie ziehst du auf andere Tasten oder Seiten. Karten verschiebst du am Namen.",
    gridHint: "Tasten kannst du ziehen, mit Strg kopieren. Entf löscht, Doppelklick öffnet einen Ordner.", ctrl: "Strg",
    title: "Einrichtung", intro: "Alles, was deckd braucht, von oben nach unten. OBS, Discord und Twitch erscheinen nur, wenn dein Ulanzi-Profil solche Tasten hat.",
    progress: "Bereit", progressOf: "{0} von {1}", again: "Erneut anmelden", recommended: "empfohlen", optional: "optional", copy: "Kopieren", copied: "Kopiert",
    ulanzi: "Ulanzi Studio", ulanziHelp: "Ulanzi Studio installieren, Tasten dort einrichten, dann beenden (auch im Infobereich).",
    profileOk: "Profil „{0}“ gefunden ({1} Seiten).", profileNone: "Noch kein Ulanzi-Studio-Profil gefunden.",
    ulanziRunning: "Ulanzi Studio läuft – deckd wartet, bis es beendet ist.", quitUlanzi: "Ulanzi Studio beenden",
    ownOk: "deckd nutzt sein eigenes Profil „{0}“ ({1} Seiten).", ownBroken: "profile.json enthält einen Fehler – siehe Log (Tasten → Einstellungen → Log öffnen).", profileGone: "Die Profildatei fehlt. Das Deck behält „{0}“, bis deckd neu startet.",
    importGo: "Profil übernehmen", importAgain: "Erneut übernehmen",
    importHint: "Kopiert das aktive Ulanzi-Profil samt Icons zu deckd. Danach braucht deckd für deine Tasten kein Ulanzi Studio mehr.",
    importAgainHint: "Spätere Änderungen in Ulanzi Studio kommen erst an, wenn du das Profil erneut übernimmst. Es wird ein neues Profil; das jetzige bleibt.",
    importNo: "Abbrechen",
    importRun: "Wird übernommen …", importOk: "Übernommen: {0} Seiten, {1} Tasten, {2} Icons.", importMissing: "Ohne einige Icons: {0}",
    deck: "Deck", deckOk: "D200 verbunden.", deckOff: "Kein D200 gefunden – bitte einstecken.", deckWait: "Wartet, bis Ulanzi Studio beendet ist.",
    autostart: "Mit Windows starten", autostartBox: "deckd mit Windows starten", autostartHint: "Ersetzt den Autostart von Ulanzi Studio; Ausschalten stellt ihn wieder her.",
    obsOk: "OBS verbunden.", obsOff: "OBS nicht erreichbar: OBS starten und Werkzeuge → WebSocket-Servereinstellungen → WebSocket-Server aktivieren.",
    discordOk: "Discord verbunden.", discordOff: "Noch nicht verbunden.",
    discordWhy: "Discord lässt nur eigene Apps lokal steuern. Du legst deshalb einmal eine kleine eigene Discord-App an (etwa 5 Minuten):",
    d1: "Öffne", d2: "„New Application“, beliebiger Name (z. B. deckd), erstellen.", d3: "OAuth2 → Redirects → Add Redirect:",
    d4: "Änderungen speichern, dann die Client ID kopieren.", d5: "Reset Secret, das Client Secret kopieren und beides hier einfügen.",
    login: "Anmelden", loginWait: "Warte …", loggedIn: "Angemeldet als {0}. Wirkt nach „Fertig“.",
    devices: "Ausgänge, zwischen denen die Discord-Geräte-Taste wechselt:",
    twitch: "Twitch-Clips", twitchOk: "Angemeldet.", twitchOff: "Nicht angemeldet: Die Clip-Taste speichert nur den OBS-Replay.",
    t1: "Öffne", t2: "Register Your Application: beliebiger Name, OAuth Redirect URL http://localhost, Kategorie „Application Integration“, Client Type „Public“. Client ID kopieren.",
    clock: "Uhr-Display", clockLabel: "Ordner, den das Uhr-Display öffnet",
    bugreport: "Fehlerbericht erstellen", bugreportHint: "Speichert eine ZIP mit Logs und Einstellungen auf dem Desktop (Benutzer- und PC-Name und Ordner werden ersetzt) und öffnet das Formular für einen Fehlerbericht – dort die ZIP anhängen.", bugreportOk: "Auf dem Desktop gespeichert: {0}",
    pauseOnly: "Nur warten", moveUp: "Nach oben", moveDown: "Nach unten", waitBefore: "Warten davor (ms)", addStep: "+ Schritt",
    widget_timer: "Timer", widget_stopwatch: "Stoppuhr", widget_counter: "Zähler", timerMinutes: "Timer-Dauer in Minuten (Druck startet und stoppt, nochmal Druck setzt zurück)", widget_countdown: "Countdown", widget_world: "Weltzeituhren", widgetSearch: "Widgets suchen …", widgetNone: "Kein Widget gefunden", widgetGroup_time: "Zeit und Datum", widgetGroup_tools: "Timer und Zähler", widgetGroup_system: "System", widgetGroup_media: "Medien", widget_system: "Auslastung", widget_battery: "Akku", batteryOf: "Akku von", variant: "Art", batteryPc: "Dieser PC", batteryNone: "Keine Geräte mit Akkuanzeige gefunden (Bluetooth-Geräte erscheinen, wenn Windows ihren Ladestand kennt).", widget_volume: "Lautstärke", widget_latency: "Ping", widget_top: "Top-Programme", widget_temps: "Temperatur", widget_playing: "Läuft gerade", countdownTarget: "Ziel (JJJJ-MM-TT HH:MM)", worldZones: "Orte (bis zu 3, Winterzeit: im Sommer zeigt deckd eine Stunde weniger)", worldAdd: "Ort hinzufügen …", device: "Gerät", brightness: "Helligkeit: {0} %", clockView: "Uhr-Display zeigt", viewClock: "Uhrzeit", viewStats: "Uhrzeit und Auslastung (CPU, RAM, GPU)", viewBackground: "Nur Hintergrundbild", viewDate: "Uhrzeit mit Datum", viewWidgets: "Widgets", themes: "Bildschirmschoner-Motive", theme_sunset: "Retro-Sonnenuntergang", theme_aurora: "Polarlicht", theme_ocean: "Ozean", theme_neon: "Neon", theme_mountains: "Berge", theme_graphite: "Graphit", pressWhat: "Druck auf das Display", pressWidget: "zeigt das nächste Widget", pressPage: "öffnet die Seite darunter", widgetsHint: "Bei mehreren Widgets zeigt ein Druck auf das Display das nächste.", widget_calendar: "Kalender", widget_words: "Uhr in Worten", widget_moon: "Mondphase", standby: "Standby nach", standbyHint: "Beim Sperren des PCs erscheint das Standby-Bild sofort.", never: "Nie", minutes: "{0} Minuten", standbyPicture: "Standby-Bild", standbyPictureHint: "Wird auf 1220 × 708 zugeschnitten. Entfernen lässt das zuletzt übertragene Bild auf dem Deck.", displayPicture: "Hintergrundbild des Uhr-Displays", backgroundHint: "Wird auf 458 × 196 zugeschnitten.", deviceHint: "Wirkt nach „Speichern“ (oben).",
    update: "Update", updateCurrent: "Installierte Version: {0}", updateCheck: "Nach Updates suchen", updateFound: "Version {0} ist verfügbar.", upToDate: "deckd ist aktuell.", updateInstall: "Version {0} installieren", updateLoading: "Wird heruntergeladen …", updateProgress: "{0} % · {1} / {2} MB · {3} MB/s", updateRestarting: "Version {0} ist installiert, deckd startet neu.", updateNow: "Jetzt aktualisieren", updateLater: "Später", updateAuto: "Automatisch nach Updates suchen", updateAutoHint: "Beim Start und alle paar Stunden fragt deckd GitHub nach einer neuen Version (nur lesend, ohne Anmeldung). Aus: deckd fragt nie von selbst.", updateUnsaved: "Erst speichern: deckd startet beim Installieren neu.", about: "Über deckd", supportKofi: "Auf Ko-fi unterstützen",
    help: "Probleme?", detailed: "Ausführliches Log (bis zum Neustart)", detailedHint: "Schreibt mehr ins Log, während du ein Problem nachstellst. Dauerhaft: [log] level = \"debug\" in deckd.toml.",
    done: "Fertig", doneHint: "Speichert alles und startet deckd neu.", doneOk: "Gespeichert. deckd startet neu.",
    expired: "Diese Seite ist abgelaufen – über „Einrichten …“ am deckd-Symbol im Infobereich neu öffnen.",
    dkOff: "Deck, wenn der PC aus ist", dkOffAllow: "Deck ausschalten, wenn der PC herunterfährt", dkOffWhat: "Wenn du deckd beendest oder Windows herunterfährt, wird das Deck dunkel statt sein Standby-Bild zu zeigen. Beim Start von deckd leuchtet es wieder. Aus: das Deck behält sein Standby-Bild. Gilt nicht bei Stromausfall oder wenn deckd abstürzt.",
    mcp: "KI-Assistenten (MCP)", mcpAllow: "Assistenten dürfen das Deck einrichten", mcpWhat: "Der Assistent kann Seiten anlegen, Tasten beschriften, Icons setzen, Tasten verschieben und eingebaute Aktionen belegen. Tasten für Programme, Dateien, Links, Hotkeys, Sounds und Plugins kann er nur verschieben, ihre Einstellungen sieht er nicht. Claudes Erlauben und Ablehnen bleiben, wo sie sind. Vor der ersten Änderung legt deckd eine Kopie des Profils an.", mcpClaude: "In Claude Code verbinden, mit diesem Befehl im Terminal:", mcpOther: "Andere Programme: dieselbe Datei als lokalen (stdio) MCP-Server eintragen, mit dem Argument --mcp.",
    claude: "Claude Code", claudeWhat: "Tasten für Claude Code: Status jeder Sitzung, Erlauben und Ablehnen von Rückfragen, Verbrauch des 5-Stunden- und des Wochenlimits.", claudeConnect: "Verbinden", claudeDisconnect: "Trennen", claudeOn: "Verbunden. Neue Sitzungen melden sich bei deckd.", claudeNone: "Claude Code wurde nicht gefunden.", claudeChanges: "Verbinden trägt deckd in die settings.json von Claude Code ein. Vorhandene Hooks und die Statuszeile bleiben, vorher wird eine Sicherung angelegt (settings.json.deckd-backup).",
    voice: "Voicechanger", voiceCableWhat: "Der Voicechanger braucht VB-CABLE, ein virtuelles Audiokabel: deckd gibt dein Mikrofon mit Effekt hinein, andere Programme hören das Ergebnis.",
    voiceCablePaid: "Berufliche Nutzung braucht eine Lizenz von VB-Audio.", voiceCableOk: "VB-CABLE ist installiert.",
    voiceStep1: "Auf der Seite oben VB-CABLE für Windows herunterladen und die ZIP-Datei vollständig entpacken.",
    voiceStep2: "VBCABLE_Setup_x64.exe mit Rechtsklick „Als Administrator ausführen“ und „Install Driver“ klicken.",
    voiceStep3: "Windows neu starten, wenn der Installer das verlangt.",
    voiceStepsAfter: "Diese Seite dabei vorher offen haben: deckd merkt sich Lautsprecher und Mikrofon, stellt sie zurück, sobald das Kabel da ist, und richtet es ein.",
    voiceTry: "Mods ausprobieren", voiceTryHint: "Ein Klick schaltet den Mod ein, der nächste wieder aus. Zum Hören „Mich hören“ einschalten, mit Kopfhörern.",
    voiceMic: "Dein Mikrofon",voiceOn: "Voicechanger eingeschaltet", voiceGone: "Nicht verfügbar: Mikrofon oder VB-CABLE fehlt.",
    voiceMonitor: "Mich hören", voiceMonitorHint: "Mit Kopfhörern, sonst pfeift es. Was du hörst, hört auch der Stream (Desktop-Audio).",
    voiceStandard: "In Discord, OBS und Spielen das Mikrofon „Standard“ wählen. Fest gewählte Geräte bleiben unverändert.", voiceWithout: "Läuft deckd nicht, ist nur das normale Mikrofon zu hören.",
    voicePages: "Seite „Voicechanger“ anlegen", voicePagesDone: "Seiten angelegt: „Voicechanger“ auf der Startseite.", voicePagesNo: "Nicht angelegt: Es gibt die Seite schon, oder auf der Startseite ist keine Taste frei.",
    voicePagesOwn: "Erst das Profil nach deckd übernehmen (Schritt 1).",
    problem: "Problem: {0}",
    tabPlugins: "Plugins", pluginInstalled: "Installiert", pluginDiscover: "Entdecken", pluginNone: "Noch kein Plugin installiert.",
    pluginOn: "Einschalten", pluginInstall: "Installieren", pluginUpdate: "Aktualisieren", pluginCopy: "Übernehmen", pluginRetry: "Nochmal versuchen",
    pluginFile: "Aus Datei installieren …", pluginFromUlanzi: "Aus Ulanzi Studio übernehmen", pluginSearch: "Plugin suchen",
    pluginLoading: "Wird geladen …", pluginListLoading: "Der Katalog wird geladen …", pluginPages: "Seiten im Katalog", pagePrev: "Zurück", pageNext: "Weiter", pageOf: "Seite {0} von {1}",
    pluginAskOn: "{0} ist fremder Programmcode und läuft mit deinen Rechten. Er kann Einstellungen deines PCs und anderer Programme ändern. Nur einschalten, wenn du dem Anbieter vertraust.",
    pluginAskRemove: "{0} entfernen? Seine Einstellungen werden gelöscht, die Tasten bleiben.",
    pluginRunning: "Läuft · {0} MB", pluginStarting: "Startet …", pluginFailed: "Startet nicht. Aus- und wieder einschalten versucht es erneut.", pluginReason: "Grund: {0}",
    pluginIdle: "Eingeschaltet. Läuft, sobald eine Taste eine Aktion von {0} benutzt.", pluginOffCount: "Aus · {0} Aktionen",
    pluginUnsupported: "Diese Art Plugin kann deckd nicht ausführen.",
    pluginHtmlCost: "Läuft in einem gemeinsamen Browser: ca. 100 MB Arbeitsspeicher, jedes weitere HTML-Plugin ca. 40 MB.",
    pluginRunningShared: "Läuft im Plugin-Browser", pluginTotal: "Plugins zusammen: {0} MB", pluginBrowser: "Plugin-Browser: {0} MB",
    pluginNoWebview: "HTML-Plugins brauchen die WebView2-Laufzeit von Microsoft, auf diesem PC wurde keine gefunden.",
    pluginNoNode: "Plugins brauchen Node.js, auf diesem PC wurde keines gefunden.", pluginGetNode: "Node.js herunterladen (ca. 38 MB)",
    pluginSources: "Plugins aus dem Ulanzi-Marktplatz, dem inoffiziellen Community Store, der OpenAction-Liste und einem Archiv alter Elgato-Plugins. deckd prüft sie nicht, und nicht jedes funktioniert: Manche im Archiv sind nur für Mac.",
    pluginAllSources: "Alle Quellen", pluginAllCategories: "Alle Kategorien", pluginSort: "Reihenfolge", sortPopular: "Meiste Downloads", sortNew: "Neueste", sortName: "Name",
    pluginChanges: "Neu in dieser Version", pluginPage: "Seite des Plugins öffnen", factSource: "Quelle", factAuthor: "Von", factVersion: "Version", factUpdated: "Stand", factDownloads: "Downloads", factSize: "Größe", factCategory: "Kategorie", factSecurity: "Prüfung des Stores", securityClean: "Keine Funde", securityFindings: "Mit Funden",
    pluginSourceDown: "{0} antwortet nicht.", source_ulanzi: "Ulanzi", source_community: "Community Store", source_openaction: "OpenAction", source_elgato: "Elgato-Archiv",
    settings: "Einstellungen", language: "Sprache", profiles: "Profile", profileNew: "Neues Profil (Kopie des jetzigen)", profileName: "Name", profileCreate: "Anlegen", profileUse: "Verwenden", profileRename: "Umbenennen", profileDeleteAsk: "„{0}“ löschen?", profileDirty: "Erst die Änderungen speichern oder verwerfen.", profilesNone: "Noch kein deckd-Profil: zuerst das Ulanzi-Profil übernehmen.", logOpen: "Log öffnen",
};

/** The text for `key`, with {0}, {1} ... replaced. */
export function t(key: string, ...args: unknown[]): string {
  return ((lang === "en" ? EN : T)[key] || key).replace(/\{(\d)\}/g, (_, i) => String(args[+i]));
}

/** A German name from deckd's action list in the window's language. */
export const word = (text: string) => (lang === "en" && WORDS[text]) || text;

export const localCatalog = (actions: Action[]): Action[] =>
  lang === "de" ? actions : actions.map((a) => ({ ...a, name: word(a.name),
    fields: a.fields.map((f) => ({ ...f, label: word(f.label), options: f.options?.map((o) => ({ ...o, label: word(o.label) })) })) }));

/** The heading of an action group; a plugin's group is called what the plugin is called. */
export const groupName = (group: string) => (group.startsWith("plugin:") ? group.slice(7) : t("group_" + group));
