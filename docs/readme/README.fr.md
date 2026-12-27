<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Un client SSH natif et gratuit pour travailler sur des serveurs distants." width="920">

---

[![Dernière version](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Plateformes](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Licence](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Communauté LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Étoiles](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Télécharger**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Documentation**](https://oxideterm.app) ·
[**Journal des modifications**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Signaler un problème**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Tableau de bord de topologie affichant le pool local et les nœuds SSH, Mosh et RDP actifs" width="920">

</div>

---

## Qu’est-ce qu’OxideTerm ?

OxideTerm est un client SSH natif, gratuit et open source pour macOS, Windows et Linux. Travailler sur un serveur, c’est souvent jongler entre plusieurs applications : PuTTY ou Xshell pour le terminal, WinSCP pour les fichiers, VS Code pour modifier la configuration et un autre outil pour surveiller la charge. Beaucoup d’allers-retours, et beaucoup de mémoire. OxideTerm réunit tout dans une seule fenêtre. Une fois connecté, les terminaux, fichiers, redirections de ports, éditeur de code et la surveillance de l’hôte sont là, avec un assistant IA quand vous en avez besoin. L’interface est dessinée nativement sur le GPU, consomme moins de 100 MB au repos et reste vive à l’ouverture, en navigation et au défilement.

## Pourquoi OxideTerm

- **Emmenez vos hôtes avec vous.** Importez depuis `~/.ssh/config` ou depuis SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell et XTerminal, avec aperçu avant enregistrement.
- **Fonctionne partout, se connecte à tout.** macOS, Windows et Linux (x64, ARM64, RISC-V, LoongArch64), ainsi qu’[iOS et Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, port série, Telnet et BLE, des anciens serveurs OpenSSH au KEX post-quantique et à SM2/SM3/SM4 (GMSSL).
- **Maintenance active et mises à jour régulières.**
- **Léger en mémoire.** Dessiné sur le GPU avec [GPUI](https://gpui.rs/), le framework de l’éditeur Zed. Sans Electron, sans WebView, sans GC. Environ 81 MB au repos sur macOS et 24 MB sur Windows, avec un historique de terminal compressé.
- **À votre goût.** Thèmes distincts pour l’application et le terminal, éditeur de thèmes intégré, effet verre dépoli, fonds image et vidéo, et jusqu’à 16 volets divisés par onglet.
- **Prêt pour le hors ligne, IA facultative.** Un interrupteur, ou l’option `--offline`, désactive les vérifications de mise à jour, l’historique des versions et les requêtes vers la boutique de plugins, tandis que les connexions locales et intranet continuent de fonctionner, idéal pour les réseaux isolés. L’IA reste désactivée tant que vous ne l’activez pas. Aucun compte et aucune télémétrie, dans tous les cas.
- **Conçu pour les agents de code.** Claude Code et Codex se connectent via ACP, les autres CLI d’agents se lancent en un clic, et grâce à MCP les agents peuvent lire vos terminaux ouverts et se connecter aux hôtes, avec des autorisations révocables. Skills `SKILL.md` et IDE distant intégré inclus.

<details>
<summary><b>Comparaison de la mémoire avec OxideTerm 1.x</b></summary>

Mémoire au repos avant et après le passage de Tauri (1.x) à GPUI natif (2.0). Les chiffres de la version 1.x incluent ses processus WebView.

| Plateforme | 1.x (Tauri) | 2.0 (native) | Réduction |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Mémoire au repos d’OxideTerm 1.x et 2.0 dans les moniteurs de processus](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Mémoire de l’historique de défilement : comparaison avec xterm.js (estimation)</b></summary>

Pour 20 terminaux conservant chacun un million de lignes, les données d’historique occuperaient **3,28 GiB** avec OxideTerm contre **26,82 GiB** avec xterm.js, soit **87,8 %** de moins.

![Pour 20 millions de lignes, l’estimation passe de 26,82 GiB avec xterm.js à 3,28 GiB avec OxideTerm, soit 87,8 % de moins.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [trois entiers de 32 bits par cellule](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [un en-tête de 56 octets](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 octets de texte](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Estimation sur un système 64 bits, avec 120 colonnes remplies de caractères ASCII dans le style par défaut, sans répétition du dernier caractère. Le surcoût des objets JavaScript et de l’allocateur, la capacité inutilisée et les ressources de rendu sont exclus. Les caractères Unicode et les styles peuvent modifier le résultat.

</details>

---

## Captures d’écran

Les connexions, les ports en écoute, les fichiers et le contenu de l’éditeur présentés dans les captures sont des exemples.

### Écran d’accueil

Rouvrez une connexion enregistrée, ouvrez un terminal local ou importez des connexions depuis l’écran d’accueil.

![Écran d’accueil d’OxideTerm avec les connexions enregistrées et les actions rapides](../../docs/screenshots/welcome.png)

### Espace de travail mixte

Un terminal SSH, un terminal local, des notes Markdown et SFTP réunis dans un même onglet. Combinez les pages de plusieurs serveurs et de votre machine dans un maximum de 16 volets.

![Espace de travail à quatre volets réunissant SSH, un terminal local, des notes et SFTP](../../docs/screenshots/mixed-workspace.png)

### Gestionnaire de connexions

Organisez les connexions enregistrées en groupes et importez-les depuis la configuration SSH ou d’autres clients.

![Gestionnaire de connexions avec des connexions de démonstration regroupées](../../docs/screenshots/session-manager.png)

### Terminal

Une session SSH. La barre latérale présente les outils disponibles sur ce serveur : terminaux supplémentaires, SFTP, IDE et redirection de ports.

![Terminal SSH avec une sortie en couleur et des actions de connexion dans la barre latérale](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Fichiers

Dossiers locaux et distants côte à côte, avec la file de transfert en dessous.

![Gestionnaire SFTP à deux volets avec file de transfert](../../docs/screenshots/sftp/sftp.png)

### IDE

Ouvrez un projet distant et modifiez ses fichiers dans des onglets.

![Projet distant ouvert dans l’IDE intégré](../../docs/screenshots/miniIDE/miniide.png)

### Redirection de ports

OxideTerm répertorie les ports en écoute sur le serveur. Redirigez-les en un clic ou utilisez une redirection rapide pour des outils comme Jupyter.

![Écran de redirection avec des raccourcis et la liste des ports en écoute sur le serveur](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Bureau à distance

Ouvrez un bureau RDP dans un onglet. Les commandes en dessous permettent d’ajuster l’affichage ou de se reconnecter.

![Bureau RDP ouvert dans l’espace de travail OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Gestionnaire d’extensions

Gérez les extensions installées et parcourez le catalogue.

![Gestionnaire d’extensions avec la liste des extensions installées et des filtres par catégorie](../../docs/screenshots/plugin-manager.png)

### Synchronisation dans le cloud

Consultez l’état et l’historique de la synchronisation chiffrée sur votre propre serveur.

![Vue d’ensemble de la synchronisation avec des informations de version et un historique de démonstration](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Voyez comment modifier un fichier dans un conteneur Docker</b></summary>

![Modification et enregistrement d’un fichier dans un conteneur Docker avec OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Fonctionnalités

Les éléments marqués *(plugin)* s’installent depuis le catalogue de plugins de l’application.

### Espace de travail

- Gestionnaire de connexions : recherche, tri, groupes, import et export des connexions, groupes imbriqués, étiquettes, couleurs, icônes et notes
- Import de `~/.ssh/config`, avec blocs `Match`, chaînes `ProxyJump` et `RemoteCommand` ; les hôtes importés restent synchronisés
- Import depuis SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell et XTerminal (SSH), avec aperçu avant enregistrement
- Filtrage des onglets : tous, pages globales, terminaux locaux ou un serveur ; les sessions masquées continuent de fonctionner
- Jusqu’à 16 volets par onglet, mêlant terminaux, SFTP, IDE, redirections, notes, paramètres et bureaux distants
- Fenêtres détachées : déplacer un onglet dans une autre fenêtre puis le ramener sans interrompre ses sessions
- Disposition de 2–16 terminaux ouverts en grille, sans reconnexion
- Palette de commandes pour les actions et connexions enregistrées, et mode Zen centré sur une page
- Profils de terminal local avec shell, répertoire initial et icône propres
- Restauration de l’espace de travail, de la taille de fenêtre, du plein écran et du placement sur les écrans au démarrage

### Terminal

- Détection des shells locaux : shells Unix, Invite de commandes, Windows PowerShell, PowerShell Core, Git Bash et Nushell
- Volets divisés avec séparateurs déplaçables ; un nouveau volet local reprend le répertoire courant
- Recherche par expressions régulières, respect de la casse et requêtes multilignes, indépendante dans chaque volet
- Intégration de Bash, Zsh, Fish, Nushell et PowerShell : répertoire courant, codes de sortie et repères de commandes ; installation sur les serveurs depuis l’application
- Repli des commandes terminées avec conservation de leur état de sortie
- Barre de commandes avec saisie multiligne, historique, complétion de commandes intégrée et personnalisée, et commandes rapides
- Suggestions approximatives depuis l’historique, et historique persistant par connexion en option
- Mode de saisie libre pour modifier la commande courante avec la souris
- Modification des collages multilignes avant envoi, avec annulation et retrait des délimiteurs de blocs de code
- Déclencheurs sur texte ou expressions régulières : envoyer une saisie, exécuter une commande rapide, lancer un programme ou rendre le résultat cliquable
- Coloration sémantique des sorties sans style : erreurs, états Git, permissions, adresses et dates ; surlignage par mots-clés et expressions régulières
- URL et chemins cliquables, horodatage par ligne à la milliseconde et marqueurs de sortie non lue sur les onglets
- Graphiques Sixel et Kitty, y compris les animations Kitty
- Mode de contrôle natif `tmux -CC` avec disposition des volets et séparateurs déplaçables
- Groupes de saisie synchronisée et envoi de commandes en texte ou hexadécimal avec cadence, intervalles et répétitions
- Commandes rapides avec groupes, épinglage, paramètres texte, choix ou secrets, et règles d’affichage par hôte
- [Journaux de session](../user-guide/en/desktop.md#session-logs) mis à jour en cours de session, avec modèles de noms de fichiers, taille maximale, durée de conservation et codes ANSI facultatifs
- Enregistrements `.cast` avec lecteur intégré
- Copier, couper et coller dans les sélections de Vim, Neovim ou Emacs, en local et dans les sessions SSH prises en charge
- Séquences Backspace et Delete et encodage du texte configurables par connexion

### Connexions

- Authentification SSH par mot de passe, clé privée, certificat OpenSSH, clé gérée, agent SSH, échange interactif au clavier ou Kerberos
- Agent SSH détecté ou endpoint personnalisé (`SSH_AUTH_SOCK` sur macOS/Linux, `\\.\pipe\openssh-ssh-agent` sur Windows), et transfert d’agent
- Clés Ed25519, RSA et ECDSA, chiffrements ChaCha20-Poly1305 et AES-GCM, ordre des algorithmes réglable et option pour serveurs anciens
- Génération et saisie des codes TOTP à une invite correspondante, sur le serveur ou chaque hôte de rebond
- Clés de sécurité FIDO (`ed25519-sk`, `ecdsa-sk`) avec demande de PIN et de contact *(plugin)*
- Chaînes d’hôtes de rebond avec authentification par saut, proxys HTTP CONNECT et SOCKS5 en amont, et ProxyCommand
- Reconnexion avec délai de grâce, restauration des redirections, reprise des transferts et réouverture des fichiers de l’éditeur sur la nouvelle connexion
- Connexion partagée par serveur ou authentification distincte pour chaque nouveau terminal
- Transfert X11 en mode de confiance ou non
- Connexions temporaires sans enregistrement ; liens `ssh://`, `telnet://`, `mosh://`, `rdp://` et `vnc://` ouverts dans l’application
- Mosh avec prédiction adaptative de l’écho local *(plugin)*
- Eternal Terminal (ET) avec amorçage SSH, sessions persistantes lors des changements de réseau, hôtes de rebond et redirection de ports locale et inverse *(plugin)*
- Telnet : négociation des options, routage par proxy et fins de ligne configurables
- Ports série : débit, bits de données, parité, bits d’arrêt, contrôle de flux, entrées/sorties hexadécimales, Break, DTR et RTS
- Terminaux Bluetooth LE via Nordic UART Service ou caractéristiques GATT personnalisées

### Fichiers et transferts

- Gestionnaire local/distant à deux volets, favoris, complétion de chemins et vues en liste ou arborescence
- Favoris associant chemins locaux et distants, enregistrés par connexion
- File avec transferts parallèles, limites de débit, temps restant, pause, reprise et nouvel essai ; les transferts SFTP interrompus reviennent en pause après redémarrage
- Écraser, ignorer ou renommer en cas de conflit, pour un fichier ou tous
- SFTP avec repli automatique vers SCP si le serveur n’a pas de sous-système SFTP
- Connexions SFTP autonomes et transferts entre serveurs relayés par l’application
- FTP et FTPS explicite
- Déposer des fichiers sur un terminal SSH pour les envoyer dans son répertoire courant
- `trz`/`tsz` (trzsz) et `rz`/`sz` (ZMODEM) dans le shell distant ; XMODEM, YMODEM et ZMODEM sur les connexions série
- Aperçus du texte, code, Markdown, images, audio, vidéo, hexadécimal et polices
- Lecteurs PDF, SQLite, certificats et fichiers binaires *(plugin)*
- Passer du terminal au même répertoire dans SFTP et envoyer un répertoire SFTP au terminal

### Éditeur et IDE

- IDE distant via SFTP, commandes shell simples ou agent distant ajoutant indexation des symboles, complétion et surveillance des fichiers
- Conversion d’un terminal inactif en IDE avec le même utilisateur, conteneur et répertoire
- Onglets, arborescence de projet avec sélection multiple, recherche de projet et remplacement par expressions régulières avec groupes de capture
- Fichiers jusqu’à 100 MiB, avec conservation de l’encodage, du BOM et des fins de ligne
- Enregistrement sûr avec gestion des conflits et sauvegarde automatique facultative au changement d’onglet
- Restauration des fichiers ouverts et modifications non enregistrées après redémarrage
- Vues Git : branches, worktrees, index, historique, compteurs d’avance/retard et états de fusion ou rebase
- Détection et exécution des tâches du projet
- Coloration syntaxique de 15 langages intégrés et de plus de 20 autres via plugins *(plugin)*
- Aperçu Markdown avec tableaux, formules et notes de bas de page

### Redirection de ports et réseau

- Redirections locales, distantes et dynamiques (SOCKS5), règles enregistrées pouvant démarrer avec la connexion
- Détection des ports en écoute sur le serveur et redirection en un clic
- Tunnels SSH autonomes sans terminal, avec démarrage facultatif au lancement de l’application
- Restauration des redirections après reconnexion ; les règles arrêtées manuellement le restent
- Proxy global et certificats approuvés du système, y compris les autorités d’entreprise, pour les requêtes réseau de l’application
- Vue de la topologie des connexions et débogage ponctuel de sockets

### Bureau à distance

- RDP et VNC : clavier, souris, presse-papiers, mise à l’échelle et reconnexion *(plugin)*
- RDP sur plusieurs écrans avec profils de qualité réseau *(plugin)*
- VNC sur VeNCrypt TLS *(plugin)*
- RDP et VNC via des hôtes de rebond SSH *(plugin)*
- Applications WSLg dans un visualiseur intégré (Windows)

### Outils d’administration

- Sur la machine locale et tout serveur SSH
- CPU, mémoire, swap, disques, réseau, charge et latence, avec courbes d’évolution
- Processus (signaux, suspension/reprise, nice), services (systemd, launchd, BSD, Windows), tâches planifiées et paquets, avec mises à niveau et désinstallations winget sur Windows
- Journaux avec préréglages et suivi, ports en écoute avec indications d’exposition et systèmes de fichiers avec alertes de manque d’espace
- Conteneurs Docker : état, ports, démarrage, arrêt, redémarrage et journaux
- Surveillance GPU/NPU : NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA et Cambricon
- Sessions tmux, Zellij et Herdr : attacher, créer, diviser et renommer
- Tableaux de bord du pool et de la matrice de connexions ; latence SSH dans la barre d’outils du terminal

### IA OxideSens

- OpenAI (dont Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama ou endpoint compatible OpenAI, avec réglage de l’effort de raisonnement
- Contexte issu des terminaux, fichiers et paramètres sélectionnés ; outils pour exécuter des commandes, piloter des programmes interactifs, modifier des fichiers et transférer des données
- Modes lecture seule, par défaut ou sans approbation, permissions par catégorie d’outils, règles de commandes et examen renforcé des actions destructrices ou liées aux identifiants
- Images jointes, branches de conversation, modification des messages et questions suivantes mises en attente
- Sous-agents en parallèle, tâches en arrière-plan et reprise des tâches après interruption
- Codex et Claude Code via ACP ; lanceurs OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code et Kimi CLI *(plugin)*
- Serveurs MCP via stdio, Streamable HTTP ou SSE historique
- Contrôle MCP externe : éditeurs et autres outils IA utilisent vos connexions via OxideTerm, avec permissions révocables par groupe d’outils
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) avec complétion `/skill-name`
- Base de notes Markdown avec recherche BM25 et vectorielle HNSW, segmentation CJK et diagrammes Mermaid dans les aperçus

### Sécurité

- Verrouillage avec Touch ID (macOS) ou Windows Hello (Windows), sans arrêter les connexions
- Mots de passe sudo/su proposés aux invites, limités à la machine locale, une connexion ou un motif d’hôte ; TOTP facultatif pour les invites à deux étapes
- Audit des opérations : filtres, durée de conservation et export JSON ou CSV
- Sessions enregistrées chiffrées avec lecture, déplacement dans la chronologie et vitesse réglable
- Examen des permissions avant l’activation de chaque plugin

### Synchronisation et sauvegarde

- Synchronisation via WebDAV, stockage compatible S3 (dont Alibaba Cloud OSS), dépôt Git, GitHub Gist, Dropbox, OneDrive, Google Drive ou HTTP JSON
- Choix des données synchronisées, fusion des modifications de plusieurs appareils et résolution de chaque conflit
- Sauvegardes de restauration et récupération après synchronisation interrompue
- Paquets `.oxide` chiffrés pour connexions, redirections, paramètres, commandes rapides et clés ; ignorer, renommer, remplacer ou fusionner à l’import
- Mode portable exécuté depuis un dossier, avec son propre magasin de clés chiffré
- Mises à jour dans l’application sur le canal stable ou bêta

### Personnalisation

- Apparence claire, sombre ou système, thèmes distincts pour l’application et le terminal, et éditeur de thèmes
- Fonds en images, animations ou vidéos, effets générés de brouillard, particules, météores et caustiques aquatiques ; packs supplémentaires *(plugin)*
- Opacité et style des coins de fenêtre
- Piles de polices avec polices CJK distinctes, ligatures et graisses ; typographie propre à l’éditeur
- Échelle de l’interface, style du curseur, marges internes et animations
- Raccourcis personnalisables et paramètres consultables par recherche et réorganisables
- 16 langues d’interface, saisie IME et texte bidirectionnel

### Plugins

| Type | Exécution | Accès |
|---|---|---|
| **Manifeste** | Extension déclarative | Aucun ; pas de code exécuté |
| **WASM** | Wasmtime/WASI ou processus auxiliaire | Seulement les capacités accordées par l’hôte |
| **Processus** | Processus local ordinaire | Même accès qu’un programme local ; sans bac à sable du système |

N’installez des plugins de type processus que depuis des sources fiables. Les plugins pour OxideTerm 1.x peuvent encore figurer dans la liste, mais 2.x ne les exécute pas.

### Outil en ligne de commande

Installez `oxideterm` depuis **Paramètres → Général → CLI Companion**. Il partage la configuration de l’application pour vérifier, automatiser et sauvegarder sans fenêtre, ou ouvrir un onglet depuis un shell. Les commandes de modification affichent un plan avec `--dry-run`, ne s’appliquent qu’avec `--yes` et conservent une sauvegarde de restauration.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Complétion pour Bash, Zsh, Fish, PowerShell et Elvish. Le [guide CLI (anglais)](../../docs/user-guide/en/cli.md) présente toutes les commandes.

---

<a id="install"></a>

## Installation

Téléchargez OxideTerm depuis la [dernière version](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| Système | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Installateur (`.exe`) · Portable (`.zip`) | Installateur (`.exe`) · Portable (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

La page de version propose aussi des archives portables, signatures et un fichier `sha256sums.txt` pour vérifier le téléchargement.

### macOS

```bash
brew install --cask oxideterm
```

### Windows

```powershell
# Winget
winget install AnalyseDeCircuit.OxideTerm

# Scoop
scoop bucket add extras
scoop install oxideterm
```

Si vous lancez l’installateur `.exe` manuellement et que SmartScreen affiche un avertissement, choisissez **Informations complémentaires → Exécuter quand même**.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / RHEL-compatible
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; updates are managed by Nix
nix run github:AnalyseDeCircuit/oxideterm
```

### Si la fenêtre ne s’affiche pas

Définissez `OXIDETERM_RENDER_PROFILE=compatibility` dans l’environnement puis relancez OxideTerm.

### Premiers pas

1. Ouvrez le **gestionnaire de connexions** et ajoutez un serveur, ou importez les hôtes de `~/.ssh/config`.
2. Connectez-vous pour ouvrir un terminal.
3. Depuis le même serveur, ouvrez SFTP, les redirections ou l’IDE.
4. Pour utiliser OxideSens, ajoutez un fournisseur IA dans les **paramètres**.

La [documentation](https://oxideterm.app) présente le reste de l’application. Pour compiler, consultez [Compiler depuis les sources](#build-from-source).

---

## Confidentialité et sécurité

- Mots de passe et clés enregistrés dans le trousseau système (macOS Keychain, Windows Credential Manager, libsecret sur Linux). Les clés des fournisseurs IA sont exclues des journaux.
- Les secrets en mémoire sont effacés par zeroize à leur libération.
- Clés d’hôte approuvées à la première utilisation puis vérifiées avec `~/.ssh/known_hosts` ; une clé modifiée est refusée.
- Le texte envoyé à un fournisseur IA est d’abord filtré pour masquer les identifiants.
- Enregistrement des sessions désactivé par défaut, chiffré sur votre appareil, exclu de la synchronisation et sans capture des frappes.
- Notifications et audit désactivés par défaut. Une fois activés, les données restent sur votre appareil, les détails sensibles sont chiffrés et seules les opérations internes à OxideTerm sont couvertes.
- Paquets `.oxide` chiffrés avec ChaCha20-Poly1305 et une clé dérivée par Argon2id (256 MB, 4 itérations).

---

<a id="faq"></a>

## FAQ

- **OxideTerm nécessite-t-il un compte, de la télémétrie ou l’IA ?**
  Non. Il n’y a ni compte ni télémétrie, et OxideSens AI est désactivé par défaut. L’option `--offline` (ou le mode hors ligne dans les paramètres) coupe les vérifications de mise à jour, l’historique des versions et les requêtes au catalogue de plugins tout en conservant les connexions locales et intranet.
- **Où sont stockés les mots de passe et les clés privées ?**
  Les identifiants sont enregistrés dans le trousseau du système (macOS Keychain, Windows Credential Manager ou libsecret sous Linux), et les secrets en mémoire sont effacés à zéro lors de leur libération. Les fichiers de configuration ne contiennent que des métadonnées non sensibles et des références sûres.
- **Puis-je importer mes hôtes existants ?**
  Oui. Importez directement depuis `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY et les paquets `.oxide`, avec aperçu avant enregistrement.
- **Que faire si la fenêtre ne s’affiche pas correctement sur mon GPU ?**
  Lancez OxideTerm avec `OXIDETERM_RENDER_PROFILE=compatibility` et consultez le [guide de dépannage](../user-guide/en/troubleshooting.md) pour GPU, Wayland/X11 et IME.
- **Où trouver la documentation CLI, API de plugins et MCP ?**
  Consultez la [référence CLI](../user-guide/en/cli.md), le [guide de développement et API de plugins](../user-guide/en/plugin-development.md), le [guide IA et MCP](../user-guide/en/ai-and-mcp.md) ainsi que le [guide utilisateur complet](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Compiler depuis les sources

Rust est nécessaire (rustup installe la version fixée dans `rust-toolchain.toml`), ainsi qu’un environnement de bureau pouvant exécuter GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Avec Nix : `nix build .#oxideterm`, `nix run .#oxideterm` ou `nix develop`. Le binaire CLI est placé dans `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Organisation

Sur ordinateur, l’interface, les sessions de terminal et SSH s’exécutent dans un même processus Rust. L’agent distant facultatif et les utilitaires de la plateforme s’exécutent séparément. L’émulateur traite la sortie du PTY ou du canal SSH, puis GPUI l’affiche. La version pour navigateur réutilise l’émulateur, la surface de rendu et l’interface de l’espace de travail, avec ses propres moyens de connexion.

`NodeRouter` distribue les connexions du pool `SshConnectionRegistry` basé sur DashMap. Terminaux, SFTP, redirections et éditeur partagent ainsi une connexion par serveur, sauf terminal configuré pour une connexion dédiée. Les états sont `connecting → active → idle → link_down → reconnecting`. Une panne de l’hôte de rebond place les serveurs en aval en `link_down`. Chaque règle de redirection a son écouteur. Après reconnexion, les sessions SFTP sont réacquises ; une opération de l’ancienne connexion n’est jamais transférée silencieusement.

```text
crates/
├── oxideterm-gpui-app/        # Desktop windows and runtime integration
├── oxideterm-gpui-web/        # Browser workspace and transports
├── oxideterm-gpui-shell/      # Shared workspace frame, tabs and pane layout
├── oxideterm-gpui-terminal/   # Desktop terminal panes and session integration
├── oxideterm-gpui-terminal-view/ # Shared canvas, input and standalone TerminalView
├── oxideterm-terminal-emulator/  # Grid, escape-sequence parsing and snapshots
├── oxideterm-terminal/        # Native sessions and transport I/O
├── oxideterm-ssh/             # SSH connections, NodeRouter, jump hosts
├── oxideterm-sftp/            # SFTP sessions and transfers
├── oxideterm-forwarding/      # Port forwarding runtime
├── oxideterm-gpui-ide/        # Remote IDE
├── oxideterm-ai/              # OxideSens: providers, MCP, RAG
├── oxideterm-cli/             # The oxideterm command
├── oxideterm-i18n/            # Locale catalogs for the 16 interface languages
└── gpui/                      # Patched Zed GPUI and Linux XIM
```

À lire (anglais) : [guide de développement](../../docs/development/README.md), [carte des crates](../../docs/development/crate-map.md) et [architecture](../../docs/user-guide/en/architecture.md).

---

## Contribuer

Code, documentation, traductions, plugins, tests et reproductions de bugs sont bienvenus. Ouvrez un ticket avant une modification importante. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) explique la préparation d’une pull request.

Un rapport de bug accompagné d’un diagnostic dont les données sensibles sont masquées facilite la correction :

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Depuis les sources, utilisez plutôt `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Contributeurs

Merci à toutes les personnes qui contribuent à améliorer OxideTerm.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Contributeurs d’OxideTerm">
  </a>
</p>

---

## Remerciements

OxideTerm repose sur ces projets open source :

- [russh](https://github.com/warp-tech/russh) et [aws-lc-rs](https://github.com/aws/aws-lc-rs) : protocole SSH et cryptographie
- [GPUI](https://gpui.rs/) : framework d’interface GPU de Zed
- [Alacritty](https://github.com/alacritty/alacritty) : origine du code de gestion de l’écran, du PTY natif et des tests de référence du [moteur de terminal d’OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty) : shells locaux, via ConPTY sur Windows
- [Tokio](https://tokio.rs) : exécution asynchrone
- [Wasmtime](https://wasmtime.dev/) : exécution des plugins WASM
- [tree-sitter](https://tree-sitter.github.io/) : coloration syntaxique de l’éditeur

---

## Liens

- [LINUX DO](https://linux.do/)

---

## Licence

OxideTerm est sous licence [GPL-3.0-only](../../LICENSE), sans restriction supplémentaire. Les mentions des dépendances figurent dans [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) et [NOTICE](../../NOTICE).

Utilisez OxideTerm uniquement sur vos systèmes ou ceux auxquels vous êtes autorisé à accéder. [LEGAL.md](../../LEGAL.md) contient la notice légale complète.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
