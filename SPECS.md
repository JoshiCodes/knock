# Knock – Spec Sheet v1

Nov 27, 2026 · @Joshua

## 1. Überblick

Knock ist ein Desktop-API-Client für REST, GraphQL und WebSocket, der auf Linux (KDE/Arch) zuhause ist, offline und ohne Account läuft und seine Collections als Plain Files im Git ablegt. Zwei Dinge sind der Grund, warum es Knock gibt: ein JSON-Body-Editor, in dem man nicht ständig Klammern tippt, und ein OAuth2/OIDC-Flow, der sich selbst um Tokens kümmert und dabei nichts versteckt (vor allem nicht die Redirect URI).

**Ziele für v1**

- Voller Alltags-Ersatz für Postman/Bruno bei REST, GraphQL und WebSocket
- Auth für praktisch alles, was einem begegnet (Basic bis OIDC, mTLS, AWS SigV4)
- JSON-Body per Form/Tree-UI bearbeitbar, verlustfrei umschaltbar auf Code
- OAuth2/OIDC komplett automatisiert: Login einmal, danach Auto-Refresh und Auto-Attach
- Collections als diff-bare Textdateien, Secrets nie im Repo
- Linux als Primärplattform: nativer Startmenü-Eintrag, Wayland und X11, Arch-Paket

**Nicht-Ziele für v1**

- Cloud-Sync, Accounts, Teams, Kommentare, Workspaces
- Mock-Server, Monitore, API-Doku-Hosting
- gRPC, MQTT, SOAP-Wizard (kommt eventuell später)
- KI-Features

**Prioritäten in diesem Dokument**

| Tag | Bedeutung |
| --- | --- |
| P0 | Muss in v1, ohne das ist es kein Client |
| P1 | Soll in v1, fliegt notfalls in v1.1 |
| P2 | Nach v1 |

**Plattformen**

- Linux (x86\_64): Primärziel, wird zuerst gebaut und getestet (KDE Plasma, Wayland und X11)
- Windows und macOS: Best Effort über den Tauri-Bundler, kein Blocker für v1 (Annahme, siehe offene Fragen)

## 2. Tech Stack und Architektur

Tauri 2 mit Rust-Core und Svelte-5-Frontend, weil das zu deinem bestehenden Stack passt (Svelte 5, Tailwind 4, Cock-Komponenten) und ein kleines, schnelles Binary liefert. Der gesamte Netzwerkverkehr läuft im Rust-Core, nicht im WebView, damit CORS, TLS-Optionen, Redirect-Kontrolle und Timing-Daten voll in deiner Hand sind.

| Schicht | Wahl | Grund |
| --- | --- | --- |
| App-Shell | Tauri 2 | Kleines Binary, Bundler für deb/rpm/AppImage/Windows/macOS |
| UI | Svelte 5, Tailwind 4, Cock | Bestehender Stack und Komponentenkit |
| Code-Editor | CodeMirror 6 | Leichtgewichtig, gut erweiterbar (Variablen-Chips, JSON-Lint) |
| HTTP | Rust: `reqwest` (rustls) oder `hyper`, HTTP/1.1 und HTTP/2 | Volle Kontrolle über TLS, Proxy, Redirects, Timing |
| WebSocket | `tokio-tungstenite` | Async, Subprotocols, eigene Header |
| GraphQL | Eigener Client auf HTTP plus Introspection | Schema für Autocomplete |
| OAuth/OIDC | Eigener Flow-Code im Core (`oauth2`/`openidconnect`-Crates prüfen) | Flow-Log und Fehlertexte selbst steuern |
| Secrets | Secret Service via `keyring` (libsecret/KWallet) | Kein Klartext im Repo |
| Lokale Daten | SQLite (History, Cookies, Token-Metadaten) | Durchsuchbar, robust |
| Scripting | `rquickjs` (QuickJS) in Sandbox | Klein, ohne Node-Abhängigkeit (P1) |

**Aufteilung**

- `knock-core` (Rust-Crate): Request-Engine, Auth, OAuth, Variablen, Collection-Parser, Runner. Kein UI-Bezug.
- `knock-app` (Tauri): Commands/Events zwischen Core und UI, Dateisystem-Watcher, Keyring.
- `knock-cli` (Rust-Binary, nutzt `knock-core`): `knock send` und `knock run` für CI und Terminal.
- Frontend: reine Darstellung und Editoren, kein eigener Netzwerkcode.

**Warum Core getrennt**

CLI und App teilen sich damit exakt dieselbe Logik. Ein Request verhält sich im Runner genauso wie in der GUI.

**UI-Kit: Cock**

Das Frontend baut auf [Cock](https://cock.joshicodes.de) (`@joshicodes/cock`, Svelte 5 und Tailwind 4, ca. 90 Komponenten, Dark Mode, Theming über Farbvariablen). Für die Umsetzung (auch durch Coding-Agents) gelten diese Quellen: [llms.txt](https://cock.joshicodes.de/llms.txt) als Index und [llms-full.txt](https://cock.joshicodes.de/llms-full.txt) mit der vollständigen Doku. Was Cock nicht hat (z. B. Code-Editor, virtualisierte Tree-Ansicht, Split-Panes), wird in Knock gebaut und bei Bedarf zurück in Cock gespielt.

## 3. Datenmodell und Dateiformat

Eine Collection ist ein Ordner mit YAML-Dateien: eine Datei pro Request, Unterordner sind Folders. Das ist diff-bar, merge-bar und lässt sich ohne Knock lesen. Der JSON-Body bleibt dabei echter JSON-Text, damit Tree-Editor und Code-Ansicht verlustfrei dasselbe Ding bearbeiten.

```
my-api/
  knock.yaml              # collection manifest: name, base settings, collection auth
  environments/
    local.yaml
    prod.yaml
    prod.secrets.yaml     # gitignored by default, or stored in keyring
  users/
    folder.yaml           # folder-level auth, headers, variables
    create-user.yaml
    list-users.yaml
  realtime/
    events.ws.yaml        # WebSocket request
```

**Beispiel: Request-Datei**

```yaml
name: Create user
type: http
method: POST
url: "{{baseUrl}}/users"
params:
  query: []
  path: {}
headers:
  - { name: Accept, value: application/json }
auth: inherit            # none | inherit | basic | bearer | oauth2 | ...
body:
  type: json
  content: |
    {
      "name": "{{userName}}",
      "roles": ["admin"]
    }
extract:
  - { var: userId, from: json, path: $.id }
assert:
  - { on: status, equals: 201 }
```

**Regeln**

- IDs sind Dateipfade, kein UUID-Zwang. Umbenennen im Dateisystem funktioniert.
- Reihenfolge der Requests in der Sidebar steht in `folder.yaml` (`order: [...]`), nicht im Dateinamen.
- Unbekannte Felder werden beim Speichern erhalten (Vorwärtskompatibilität).
- Dateien werden bei Änderungen von außen (Git-Pull, Editor) live neu geladen.
- Secrets (Passwörter, Client Secrets, Tokens) stehen nie in Request-Dateien. Dort steht nur `{{secret.name}}`, der Wert kommt aus Keyring oder `*.secrets.yaml`.
- Format ist versioniert (`version: 1` im Manifest), mit Migrationspfad.

## 4. Request-Editor und Response-Viewer

**HTTP-Requests (REST)**

| Feature | Prio | Details |
| --- | --- | --- |
| Methoden | P0 | GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS, plus freie Methode |
| URL-Leiste | P0 | Variablen-Highlighting, Query-Params bidirektional mit Params-Tabelle synchron |
| Path-Params | P0 | `:id` in der URL wird zur editierbaren Zeile |
| Headers | P0 | Tabelle mit Enable-Checkbox, Autocomplete für Namen und gängige Werte, Bulk-Edit als Text |
| Body-Typen | P0 | none, JSON, raw (text, XML, HTML), `x-www-form-urlencoded`, multipart (Dateien), binary |
| Request-Settings | P0 | Timeout, Redirects folgen (max N), TLS-Verify an/aus, HTTP-Version (1.1, 2, auto) |
| Client-Zertifikate | P1 | mTLS pro Host, PEM oder PKCS#12 |
| Proxy | P1 | `HTTP(S)_PROXY`/`NO_PROXY` respektieren, pro Collection überschreibbar, eigene CA-Bundles |
| Cookie-Jar | P1 | Pro Collection, einsehbar und löschbar, pro Request abschaltbar |
| Docs pro Request | P1 | Markdown-Notizfeld |

**GraphQL**

- P0: Query-Editor mit Syntax-Highlighting, Variables als JSON (nutzt den JSON-Editor aus Abschnitt 5), Operation-Name, Header.
- P0: Introspection per Knopfdruck, Schema wird gecacht.
- P1: Autocomplete und Validierung gegen das Schema, Schema-Explorer als Seitenleiste.
- P2: Subscriptions über `graphql-transport-ws`.

**WebSocket**

- P0: URL, eigene Header, Subprotocols, Auth wie bei HTTP (Bearer, OAuth-Token wird im Handshake mitgeschickt).
- P0: Message-Composer (Text, JSON mit dem JSON-Editor, Binary als Hex oder Datei), Senden per Strg+Enter.
- P0: Live-Log mit Richtung (gesendet/empfangen), Zeitstempel, Größe; Filter und Suche; JSON-Nachrichten klappbar.
- P1: Gespeicherte Nachrichten pro Request, Auto-Reconnect mit Backoff, Ping/Pong-Anzeige, Log als Datei exportieren.
- P2: SSE als eigener Request-Typ (technisch wenig Aufwand, deshalb direkt nach v1).

**Response-Viewer**

- P0: Status, Zeit, Größe; Body mit Pretty-Print und Syntax-Highlighting (JSON, XML, HTML, Text); Raw-Ansicht; Header-Tab; Cookie-Tab.
- P0: Große Bodies (bis 50 MB) ohne UI-Freeze durch virtualisierte Anzeige; darüber Streaming auf Platte mit Hinweis.
- P0: JSON-Ansicht mit Klappen, Suche und Filter per JSONPath; Pfad eines Knotens per Klick kopieren.
- P1: Timeline-Tab: DNS, TCP, TLS, TTFB, Download, Redirect-Kette, genutzte HTTP-Version und Cipher.
- P1: Preview für Bilder, PDF, HTML (sandboxed); Response als Datei speichern.
- P1: Response-Vergleich mit der letzten Antwort desselben Requests (Diff).

## 5. JSON-Body-Editor (Form/Tree)

Der Body-Tab für JSON hat zwei gleichberechtigte Ansichten auf denselben Text: **Form** (Tree mit Eingabefeldern) und **Code** (CodeMirror). Umschalten per Toggle oder Strg+Shift+J, ohne Verlust von Key-Reihenfolge oder Variablen.

**Form-Ansicht (P0)**

- Jede Zeile: Key, Typ-Dropdown (string, number, boolean, null, object, array), Wert-Feld.
- Objekte und Arrays klappbar, Kinder eingerückt. Zeile hinzufügen, duplizieren, löschen, per Drag-and-drop umsortieren (Arrays und Object-Keys).
- Typwechsel versucht den Wert zu konvertieren (`"5"` zu `5`), sonst Warnung statt stiller Datenverlust.
- Wert-Feld je Typ: Textfeld, Number-Input, Toggle, `null`-Badge; mehrzeiliger String öffnet ein Popover.
- Variablen `{{var}}` sind in jedem String-Feld als Chip dargestellt, mit Autocomplete beim Tippen von `{{`. Hover zeigt aufgelösten Wert und Quelle (siehe Abschnitt 8).
- Variable als ganzer Wert (z. B. Zahl): Typ "variable" erzeugt `{{count}}` ohne Anführungszeichen, die Code-Ansicht bleibt dadurch gültiges Template.
- Große Zahlen (>2^53) bleiben als Text erhalten, werden nie als Float zerrundet.

**Code-Ansicht (P0)**

- JSON-Lint inline, Auto-Closing von Klammern, Format und Minify per Shortcut, Kommentare nur optional (JSONC-Toggle, wird beim Senden entfernt).
- Fehler zeigen Zeile und Spalte; bei ungültigem JSON ist die Form-Ansicht ausgegraut mit Hinweis statt leerer Tree.

**Komfort**

- P0: Einfügen von JSON aus der Zwischenablage in die Form-Ansicht (Rechtsklick auf Knoten: "Einfügen als Kind").
- P0: "Von Response übernehmen": Teil der letzten Antwort per Klick als Body-Vorlage übernehmen.
- P1: JSON Schema oder OpenAPI-Schema pro Request anhängen: Form schlägt Felder vor, markiert Pflichtfelder, zeigt Enums als Dropdown und validiert live.
- P1: Body aus OpenAPI-Operation generieren (Beispielwerte aus dem Schema).
- P2: Generatoren für Testdaten (`{{$randomEmail}}` u. ä.) mit Vorschau.

**Wiederverwendbar**

Derselbe Editor wird für GraphQL-Variables, WebSocket-Nachrichten und Token-Request-Zusatzparameter genutzt, damit es nur einen JSON-Editor gibt.

## 6. Authentication

Auth lässt sich auf Collection-, Folder- und Request-Ebene setzen und wird nach unten vererbt (`inherit`). Ein Tab "Vorschau" zeigt, welche Header, Query-Params oder Body-Felder die Auth am Ende erzeugt, mit maskierten Secrets.

| Typ | Prio | Hinweise |
| --- | --- | --- |
| None / Inherit | P0 | Vererbung Collection → Folder → Request |
| Basic | P0 | Base64 live in der Vorschau |
| Bearer | P0 | Prefix konfigurierbar (`Bearer`, `Token`, ...) |
| API Key | P0 | Header, Query oder Cookie |
| OAuth 2.0 | P0 | Alle Flows, siehe Abschnitt 7 |
| OpenID Connect | P0 | Discovery, ID-Token, UserInfo, siehe Abschnitt 7 |
| Digest | P1 | MD5 und SHA-256, qop auth/auth-int |
| JWT-Bearer (selbst signiert) | P1 | Claims-Builder, HS256/384/512, RS256/384/512, ES256/384, EdDSA; Key aus Datei oder Secret |
| AWS Signature v4 | P1 | Region, Service, Session-Token, Signatur über Header oder Query |
| mTLS (Client-Zertifikat) | P1 | PEM oder PKCS#12, Passphrase aus Keyring |
| OAuth 1.0a | P1 | HMAC-SHA1/256, RSA-SHA1/256, PLAINTEXT |
| Hawk | P2 |  |
| NTLM / Negotiate | P2 | Kerberos nur falls Bedarf |
| Custom (Script) | P2 | Auth als Pre-Request-Script, siehe Abschnitt 9 |

**Regeln**

- Werte kommen aus Variablen und Secrets, nie hart in der Request-Datei.
- Pro Request lässt sich eine geerbte Auth gezielt überschreiben oder abschalten.
- Auth-Fehler (401/403) zeigen im Response-Viewer einen Hinweis, welche Auth tatsächlich gesendet wurde und woher sie kam (Request, Folder oder Collection).
- Dieselbe Auth-Konfiguration gilt für HTTP, GraphQL und den WebSocket-Handshake.

**Debugbarkeit gilt für jeden Auth-Typ (P0)**

Egal ob Basic, Digest, SigV4 oder OAuth: Auth ist nie eine Black Box. Jeder Request hat einen Auth-Debug-Tab (Details in Abschnitt 7, "Auth-Debugger"), der zeigt, was berechnet und gesendet wurde und warum es ggf. abgelehnt wurde.

## 7. OAuth 2.0 und OIDC (automatisiert und transparent)

Das Kernversprechen: einmal einloggen, danach holt Knock Tokens selbst, erneuert sie und hängt sie an, und bei jedem Schritt kann man sehen, was passiert. Alles, was bei Bruno "undurchsichtig" war, wird hier sichtbar gemacht.

**Setup**

- P0: **Issuer-URL eingeben, Discovery läuft** (`/.well-known/openid-configuration`, Fallback `oauth-authorization-server`): Authorize-, Token-, UserInfo-, JWKS-, Revocation- und End-Session-Endpoint, unterstützte Scopes, Grants und PKCE-Methoden werden automatisch gefüllt. Manuelle Eingabe bleibt möglich.
- P0: **Redirect URI steht ganz oben im Config-Panel**, mit Copy-Button und Hinweis: "Genau diese URL beim Provider als erlaubte Redirect URI eintragen." Standard ist `http://127.0.0.1:<port>/callback` mit konfigurierbarem festem Port (Default z. B. 53127). Warnung bei `localhost` vs. `127.0.0.1`, denn viele Provider matchen exakt.
- P0: Client ID, Client Secret (aus Secrets), Scopes (Chips mit Vorschlägen aus Discovery), Audience/Resource und beliebige Zusatzparameter für Authorize- und Token-Request (`prompt`, `login_hint`, `acr_values`, ...).
- P0: Client-Authentifizierung: `client_secret_basic`, `client_secret_post`, none (Public Client). P1: `private_key_jwt` (umgesetzt). P2: mTLS-Client-Auth.

**Grant Types**

| Grant | Prio | Verhalten |
| --- | --- | --- |
| Authorization Code + PKCE (S256) | P0 | Standard. Browser öffnet sich, Loopback-Listener fängt den Code ab, `state` und `nonce` werden geprüft |
| Client Credentials | P0 | Komplett headless, kein Browser |
| Refresh Token | P0 | Automatisch, siehe unten |
| Device Code | P1 | Zeigt User-Code und URL groß, pollt im Hintergrund |
| Password (ROPC) | P1 | Mit Deprecation-Hinweis |
| Implicit | P2 | Nur mit Deprecation-Warnung |
| JWT-Bearer / Token Exchange | P2 |  |

**Alternative Redirect-Modi (P1)**

- Custom Scheme (`knock://callback`), falls der Provider keine Loopback-URLs erlaubt (registriert einen Deep-Link-Handler im `.desktop`-File)
- Manuelles Einfügen: Provider leitet auf eine feste HTTPS-Seite, der Nutzer kopiert die URL oder den Code in ein Feld in Knock

**Automatisierung**

- P0: Vor jedem Request prüft Knock das Token. Fehlt es oder läuft es in weniger als 30 s ab, wird es per Refresh Token erneuert. Ist das nicht möglich, startet der Login-Flow (bei Client Credentials einfach ein neuer Token-Request).
- P0: Bei 401 mit abgelaufenem Token: einmal refreshen und den Request genau einmal wiederholen (abschaltbar).
- P0: Token-Ablage pro Kombination aus Issuer, Client ID, Scopes und Environment. Mehrere Environments dürfen eigene Logins haben, ohne sich zu überschreiben.
- P0: Token wird als Header (`Authorization: Bearer ...`), Query-Param oder Body-Feld angehängt. Zur Auswahl: Access Token oder ID Token.
- P1: Token mit einem Klick teilen: Variable `{{oauth.<name>.access_token}}` für Requests, die ihn manuell brauchen.

**Transparenz und Debugging (der eigentliche Mehrwert, Details im Auth-Debugger unten)**

- P0: **Flow-Log**: jeder Schritt als Eintrag (Discovery, gebaute Authorize-URL mit allen Parametern, eingegangener Redirect roh, Token-Request und -Response, Refresh). Tokens sind im Klartext lesbar, Maskierung per Schalter (siehe Auth-Debugger).
- P0: **Fehler im Klartext**: Felder `error` und `error_description` des Providers prominent, dazu Hinweise für häufige Fälle (`redirect_uri_mismatch` → zeigt gesendete und vermutlich registrierte URI nebeneinander; `invalid_scope`, `invalid_client`, PKCE erforderlich, `state`-Mismatch).
- P0: **Token-Inspector**: JWT dekodiert (Header, Claims, `exp`/`iat` als Countdown und Datum), Scopes, Audience, Aussteller.
- P1: Signaturprüfung per JWKS, ID-Token-Validierung (`nonce`, `at_hash`, `aud`, `iss`, `exp`).
- P1: Buttons für UserInfo-Abfrage, Token Introspection (RFC 7662), Revoke (RFC 7009) und RP-Initiated Logout (`end_session_endpoint`).

**Auth-Debugger (P0)**

Bei Bruno kommt bei einem fehlgeschlagenen Login fast nichts zurück. Knock hat dafür ein eigenes Debug-Panel, das den gesamten Flow Schritt für Schritt zeigt und bei einem Fehler genau markiert, wo und warum er passiert ist.

**1. Schritt-Timeline**

- Das Panel öffnet sich automatisch bei jedem Fehler im Auth-Flow und ist jederzeit manuell öffnbar (Tab neben der Response, auch als abdockbares Fenster).
- Jeder Schritt hat Status (ok, Fehler, übersprungen), Dauer und Zeitstempel.
- Schritte beim Authorization-Code-Flow: Config prüfen → Discovery → Authorize-URL bauen → Browser öffnen → Auf Callback warten (Listener-Status mit Port live) → Callback empfangen → `state` prüfen → Token-Request → Token-Response parsen → ID-Token validieren → Token speichern → Token an Request anhängen → Request senden.
- Der erste fehlgeschlagene Schritt ist rot markiert und trägt eine Zeile "Hier ist es gescheitert" mit Ursache und konkretem Hinweis, was zu tun ist.
- Steps, die wegen eines gültigen Tokens übersprungen wurden, werden trotzdem angezeigt ("Token noch 12 min gültig, kein Refresh nötig").

**2. Jeder Schritt aufklappbar, mit Rohdaten**

- HTTP-Austausch vollständig: URL, Methode, Header, Body des Requests und Status, Header, Body der Response, jeweils roh und formatiert.
- Authorize-URL zerlegt in ihre Parameter (`client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, ...), jeder Wert einzeln kopierbar.
- Der eingegangene Callback wird roh angezeigt (komplette URL mit Query), auch wenn der Provider nur einen Fehler zurückschickt.
- Button "Als cURL kopieren" für jeden ausgehenden Request (Token-Request, Refresh, UserInfo), um ihn außerhalb von Knock nachzustellen.

**3. Tokens lesbar**

- Access-, Refresh- und ID-Token werden als Baum dargestellt: JWT-Header, Payload, Signaturstatus. Claims mit Kurz-Erklärung (`iss`, `aud`, `sub`, `exp`, `iat`, `nbf`, `scope`, `azp`, `nonce`).
- Zeiten als Datum und relativ ("läuft in 4 min ab"), dazu Abweichung zwischen lokaler Uhr und `Date`-Header des Servers.
- Warnungen direkt am Token: abgelaufen, `nbf` in der Zukunft, `aud` passt nicht zur Ziel-API, erwarteter Scope fehlt.
- Nicht-JWT-Tokens (opak) werden als solche gekennzeichnet, mit Button für Introspection.
- Tokens sind im Debug-Panel standardmäßig **im Klartext** sichtbar (lokal, nur auf deinem Rechner). Ein globaler Schalter "Secrets maskieren" schaltet auf Maskierung um. Exporte und geteilte Logs sind immer maskiert, außer man deaktiviert das explizit pro Export.

**4. Diagnosen mit Klartext**

Regelbasierte Erkennung der häufigsten Fehler, jeweils mit "Warum" und "Was tun":

| Fehler | Was Knock zeigt |
| --- | --- |
| `redirect_uri_mismatch` | Gesendete Redirect URI, Hinweis auf exakten Vergleich (Port, `localhost` vs. `127.0.0.1`, Slash am Ende), Copy-Button zum Eintragen beim Provider |
| `state`-Mismatch oder fehlender `state` | Erwartet vs. empfangen; Hinweis auf zwei parallele Logins oder wiederverwendeten Tab |
| `invalid_grant` | Code bereits benutzt oder abgelaufen, Refresh Token rotiert oder widerrufen, PKCE-Verifier passt nicht |
| `invalid_client` / `unauthorized_client` | Falsche Client-Auth-Methode (Basic vs. Post), Secret leer, Grant für diesen Client nicht erlaubt |
| `invalid_scope` | Angefragte Scopes gegen die in Discovery gemeldeten gehalten |
| PKCE-Fehler | Ob der Provider PKCE verlangt und welche Methode er unterstützt |
| Callback-Timeout | Browser nicht gestartet, Port belegt, Firewall, falscher Redirect-Modus |
| TLS-/Zertifikatsfehler bei Discovery | Kette und Fehlerursache, Hinweis auf eigene CA |
| 401/403 trotz gültigem Token | Welcher Token mit welchem Prefix gesendet wurde, `aud`- und Scope-Prüfung gegen die API |

**5. Einzelne Schritte wiederholen**

- Token-Request, Refresh, Discovery, UserInfo und Introspection lassen sich einzeln erneut auslösen, ohne den Browser-Login zu wiederholen.
- Parameter vor dem Wiederholen editierbar ("was passiert, wenn ich den Scope ändere oder den Client-Auth-Mode wechsle?"). Hinweis, dass Authorization Codes nur einmal gültig sind.
- "Test connection" ohne echten Request: prüft Discovery, Erreichbarkeit von Token-Endpoint und JWKS und bei Client Credentials einen kompletten Token-Abruf.

**6. Verlauf und Teilen**

- Die letzten 20 Flows pro Config bleiben im Debug-Verlauf erhalten, auch erfolgreiche, zum Vergleichen mit einem fehlgeschlagenen.
- Export eines Flows als JSON oder Markdown (maskiert), damit man ihn im Ticket oder beim Provider-Support posten kann.

**7. Debug für alle anderen Auth-Typen (P1)**

- Digest: Challenge vom Server, berechnete Response, verwendeter `nonce` und `qop`.
- AWS SigV4: Canonical Request, String to Sign, Signing Key-Ableitung und Signatur Schritt für Schritt.
- JWT (selbst signiert): Header, Claims und Signatur im Klartext, plus Prüfung mit dem hinterlegten Schlüssel.
- mTLS: Handshake-Verlauf, gesendete Zertifikatskette, Fehlergrund bei Ablehnung.
- Basic, Bearer, API Key: der exakt gesendete Header, mit Hinweis, falls ein Variablen-Platzhalter leer aufgelöst wurde.

**8. CLI**

- `knock auth debug <config>` gibt dieselbe Schrittfolge im Terminal aus, `--verbose` zeigt Roh-HTTP, `--reveal` zeigt Tokens im Klartext (Default maskiert, weil Terminal-Output oft in CI-Logs landet).

**Sicherheit**

- Access-, Refresh- und ID-Tokens liegen im Keyring, nicht in Dateien und nicht im Git.
- Der Loopback-Listener bindet nur an `127.0.0.1`, akzeptiert genau einen passenden Callback und schaltet sich danach ab (Timeout 5 Minuten).
- Der Browser-Login nutzt den System-Browser (Passkeys, SSO, Passwortmanager funktionieren), kein eingebettetes WebView.

**Abnahme**

Flow gegen Keycloak und gegen einen eigenen OIDC-Server (z. B. Sigil) funktioniert inklusive Auto-Refresh, plus ein Provider mit strikter Redirect-URI-Prüfung (GitHub oder Google).

## 8. Environments, Variablen, Secrets

Variablen nutzen die Syntax `{{name}}` überall: URL, Header, Body, Auth-Felder, Scripts. Auflösung von eng nach weit, der engste Scope gewinnt.

| Scope (eng → weit) | Prio | Quelle |
| --- | --- | --- |
| Runtime | P0 | Per Extract oder Script gesetzt, nur während der Session (optional persistent) |
| Request | P0 | In der Request-Datei |
| Folder | P0 | `folder.yaml` |
| Environment | P0 | `environments/<name>.yaml`, per Dropdown oben rechts wechselbar |
| Collection | P0 | `knock.yaml` |
| Global | P1 | App-weit, nicht im Repo |

**Features**

- P0: Hover über eine Variable zeigt aufgelösten Wert und Scope. Undefinierte Variablen werden rot markiert, Senden warnt davor.
- P0: Secrets: Variablen mit Flag `secret` landen im Keyring (oder in einer gitignorten `*.secrets.yaml`) und werden in UI, Logs und History maskiert. Zugriff als `{{secret.name}}` oder normal als Variable.
- P0: Dynamische Variablen: `{{$uuid}}`, `{{$timestamp}}`, `{{$isoDate}}`, `{{$randomInt}}`, `{{$base64(...)}}`.
- P0: Extract-Regeln pro Request: Wert aus Response per JSONPath, Header, Cookie oder Regex in eine Runtime-Variable schreiben (für Chaining).
- P1: Verschachtelte Variablen (`{{base}}/{{version}}`), Zyklen werden erkannt und gemeldet.
- P1: Environment-Farbe und Warnbanner für Prod ("Du sendest gegen prod") mit optionaler Bestätigung bei DELETE und PUT.

## 9. Assertions, Scripting, Runner

Erst deklarativ, Scripts nur als Power-Option. So bleibt der Alltag klickbar und diff-bar.

**Assertions (P0)**

- Pro Request als UI-Zeilen: Status, Header, Response-Zeit, JSON-Pfad (`equals`, `contains`, `exists`, `type`, `matches`, `gt`/`lt`), Body-Größe.
- Ergebnis als grün/rot im Response-Viewer, mit Soll- und Ist-Wert.

**Scripting (P1)**

- Pre-Request- und Post-Response-Script in JavaScript, ausgeführt in QuickJS-Sandbox: kein Dateisystem, kein Netzwerk außer über `knock.send()`, Timeout pro Script.
- API: `knock.request` (lesen/ändern), `knock.response`, `knock.vars.get/set`, `knock.env`, `knock.send(...)`, `knock.test(name, fn)`, `knock.assert(...)`.
- Importierte Scripts (z. B. aus Postman) werden nie automatisch ausgeführt, erst nach Bestätigung.

**Runner (P1)**

- Ordner oder ganze Collection der Reihe nach ausführen, mit gewähltem Environment, Abbruch bei erstem Fehler optional, Verzögerung zwischen Requests.
- Ergebnisliste mit Assertions pro Request und Gesamtzeit, Export als JSON und JUnit-XML.
- P2: Datengetriebene Läufe mit CSV/JSON (eine Iteration pro Zeile), paralleles Ausführen.

## 10. Import, Export, CLI, History

**Import (P0 zuerst die Umzugshelfer)**

| Quelle | Prio |
| --- | --- |
| cURL (Einfügen in die URL-Leiste oder Strg+V in die Sidebar) | P0 |
| Postman Collection v2.1 und Environments | P0 |
| Bruno Collections (`.bru`) | P0 |
| OpenAPI 3.x / Swagger 2 (Requests plus Schemas für den JSON-Editor) | P1 |
| Insomnia Export | P1 |
| HAR | P2 |

**Export (P1)**

- Code-Snippets pro Request: cURL, `fetch`, Python (`requests`, `httpx`), HTTPie, Go, PowerShell; Variablen aufgelöst oder als Platzhalter.
- Collection als Postman v2.1 und als OpenAPI (best effort).

**CLI (`knock`)**

- P1: `knock send <file> --env prod` schickt einen Request, `knock run <folder> --env prod` führt einen Ordner aus; Exit-Code ungleich 0 bei fehlgeschlagener Assertion.
- P1: Reporter: pretty, JSON, JUnit. Secrets aus Keyring oder ENV-Variablen (`KNOCK_SECRET_<NAME>`), damit es in CI läuft.
- P1: OAuth: nutzt gespeicherte Tokens inklusive Refresh. `knock auth login <config>` startet den Browser-Flow auch ohne GUI.

**History**

- P0: Lokale History in SQLite (Request, Status, Zeit), durchsuchbar, erneut sendbar. Secrets maskiert.
- P1: Responses in der History speicherbar mit Größenlimit (Default 1 MB pro Eintrag, 500 MB gesamt), Aufbewahrung konfigurierbar.
- P1: "Als Request speichern" aus einem History-Eintrag.

## 11. UI/UX, Nicht-funktionales, Sicherheit

**Layout und Bedienung**

- P0: Sidebar mit Collection-Baum (Drag-and-drop, Umbenennen, Duplizieren, Suche mit Fuzzy-Match), Tabs mit Vorschau-Tab (Einfachklick öffnet ersetzbar, Doppelklick pinnt), Request- und Response-Pane nebeneinander oder übereinander umschaltbar.
- P0: Kommandopalette (Strg+K): Requests, Environments, Aktionen.
- P0: Shortcuts: Strg+Enter senden, Strg+S speichern, Strg+T neuer Tab, Strg+W Tab schließen, Strg+L URL fokussieren, Strg+E Environment wechseln, Strg+Shift+J JSON Form/Code.
- P0: Dark, Light, System, auf Basis der Cock-Design-Tokens. Logo, Farben und weitere visuelle Vorgaben stehen in DESIGN.md im Repo und sind für die UI verbindlich.
- P1: Tastaturbedienung für alles Wichtige, sichtbare Fokus-Zustände, skalierbare Schrift.

**Linux-Integration (P0)**

- `.desktop`-Datei mit Icon und MIME-Handler, taucht im KDE-Startmenü auf.
- Native Datei-Dialoge über XDG-Portal, Wayland und X11 getestet, HiDPI.
- Pakete: `PKGBUILD` (`knock-bin` im eigenen Pacman-Repository), AppImage, deb, rpm. P1: Flatpak. Windows (MSI/NSIS) und macOS (DMG) als Best Effort.

**Linux-Zielplattformen**

| Distro | Prio | Umsetzung |
| --- | --- | --- |
| Arch Linux (inkl. CachyOS) | P0 | Primärziel. `PKGBUILD` für AUR (`knock-bin` und `knock`), Abhängigkeit `webkit2gtk-4.1`. Getestet auf CachyOS mit KDE Plasma (Wayland und X11) |
| Ubuntu (22.04 LTS und neuer) | P1 | Optionales Ziel. `.deb`, gebaut in einem Ubuntu-22.04-Container (ältestes Ziel, damit das Paket auch auf neueren Versionen läuft), damit glibc und `libwebkit2gtk-4.1` zur Zielversion passen. CI-Smoke-Test: installieren, starten, einen Request senden |
| Sonstige (Fedora, Debian, ...) | P2 | `.rpm`, AppImage und später Flatpak als distro-unabhängiger Weg |

Beide Ziele bekommen dieselben Features, nur die Pakete unterscheiden sich. Ubuntu-spezifische Probleme (z. B. ältere WebKitGTK-Versionen) blockieren kein Arch-Release.

**Nicht-funktionale Anforderungen**

| Thema | Ziel |
| --- | --- |
| Kaltstart bis bedienbar | unter 1,5 s auf aktueller Hardware |
| RAM im Leerlauf | unter 250 MB |
| Große Collections | 5.000 Requests ohne spürbares Laggen in der Sidebar |
| Große Responses | 50 MB ohne UI-Freeze |
| Offline | Alles außer den Requests selbst funktioniert ohne Netz |
| Telemetrie | Keine. Kein Account, keine Update-Pings ohne Opt-in |
| Lizenz | MIT |
| UI-Sprache | Nur Englisch: App-UI, Fehlermeldungen, Auth-Diagnosen, CLI-Ausgaben, Code, Kommentare, Docs. Deutsche UI-Texte in diesem Spec sind nur Beschreibung und werden auf Englisch umgesetzt. Strings liegen zentral, damit spätere Übersetzungen möglich wären (nicht geplant). |

**Sicherheit**

- TLS-Verifikation standardmäßig an; Abschalten ist pro Request sichtbar markiert.
- Secrets nur im Keyring oder gitignorter Datei, in Logs und History maskiert; Export ohne Secrets als Default.
- Scripts laufen sandboxed, Importe führen nie automatisch Code aus.
- WebView lädt keine Remote-Inhalte; HTML-Preview läuft in einem iframe mit `sandbox`.
- Updates: nur über Paketmanager oder manuelle Downloads in v1, kein Auto-Updater.

## 12. Milestones, Definition of Done, offene Fragen

v1 ist fertig, wenn alle P0-Punkte stehen und du Knock eine Woche lang statt Bruno benutzt hast, ohne zurückzuwechseln. P1-Punkte, die nicht fertig werden, rutschen nach v1.1.

| Milestone | Inhalt | Fertig, wenn |
| --- | --- | --- |
| M0 Skeleton | Tauri-App, Core-Crate, Collection-Parser, Sidebar, Tabs | Collection aus Dateien lädt, Request wird gespeichert |
| M1 REST-Kern | Request-Editor, Response-Viewer, Settings, Cookies, History | Alltags-Requests laufen, große Bodies freezen nicht |
| M2 Variablen und JSON-Editor | Environments, Secrets, Extract, Form/Tree-Editor | JSON-Body komplett ohne Tippen von Klammern baubar |
| M3 Auth-Basis | None, Basic, Bearer, API Key, Digest, JWT, AWS SigV4, mTLS, OAuth 1.0a | Jeder Typ gegen einen Testserver verifiziert |
| M4 OAuth/OIDC | Alle P0/P1-Flows, Auto-Refresh, Flow-Log, Token-Inspector | Abnahme aus Abschnitt 7 bestanden, Auth-Debugger zeigt jeden Schritt und jeden Fehler |
| M5 GraphQL und WebSocket | Query-Editor, Introspection, WS-Composer und -Log | Gegen echten GraphQL-Server und WS-Echo getestet |
| M6 Import, CLI, Runner | Postman/Bruno/cURL-Import, `knock run`, Assertions, Scripts | Eigene Bruno-Collection lässt sich importieren und läuft |
| M7 Packaging und Polish | PKGBUILD, AppImage, deb, rpm, Shortcuts, Dark/Light, Doku | Installation über Pacman/AUR und Startmenü-Eintrag funktionieren; .deb installiert und startet auf Ubuntu 22.04 und 24.04 |

**Risiken**

- WebKitGTK unter Wayland ist die größte technische Unbekannte. Bei Yaak (ebenfalls Tauri) tauchen auf Arch Fehlermeldungen zu WebKit und explicit sync auf, siehe die Kommentare beim [AUR-Paket yaak-bin](https://aur.archlinux.org/packages/yaak-bin). Plan: in M0 auf deinem Setup (CachyOS, KDE, Wayland) testen. Wenn es hakt, ist Electron die Ausweichlösung, der Rust-Core wird dann zu einem Node-/Sidecar-Prozess.
- OAuth-Provider verhalten sich uneinheitlich (Redirect-Matching, PKCE-Pflicht, Scope-Namen). Deshalb das Flow-Log und die Abnahme gegen mehrere Provider.
- Scope: das hier ist ein großer v1-Umfang. Die P1-Markierungen sind das Sicherheitsventil.

**Entscheidungen** (früher offene Fragen)

- [x] Windows und macOS laufen als Best Effort mit, nicht blockierend. macOS-Builds sind universal.
- [x] Tauri. WebKitGTK unter Wayland läuft; falls das Fenster leer bleibt, hilft `WEBKIT_DISABLE_DMABUF_RENDERER=1` (die Pakete setzen es).
- [x] Scripting kommt in v1, aber schlank: Pre-Request- und Post-Response-Script pro Request, ohne `knock.send()`. Mehr erst in v1.x.
- [x] JSON-Schema/OpenAPI-gestützte Formulare sind in v1.
- [x] SSE nicht in v1.
- [x] Lizenz MIT.
- [x] Format YAML, eine Datei pro Request.

**Abweichungen von diesem Spec, bewusst**

- Arch-Pakete kommen aus einem eigenen, signierten Pacman-Repository (`knock-bin`) statt aus dem AUR. Die PKGBUILDs liegen in `packaging/arch/`.
- Updates: Linux nur über Paketmanager. Für macOS und Windows gibt es signierte Updates, die erst nach Opt-in in den Einstellungen geprüft werden.
- Stabilität des Formats: `version: 1` bleibt ab v1.0 kompatibel. Neue Felder sind optional, unbekannte Felder bleiben beim Speichern erhalten; eine inkompatible Änderung bekäme `version: 2` und eine Migration.
