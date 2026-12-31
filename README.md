<p align="center"><img src="assets/hull-256.png" width="96" alt="Logo Hullk"></p>

<h1 align="center">Hullk</h1>

<p align="center">Fork français et personnalisé de <a href="https://github.com/vyeos/hull">Hull</a> — un shell léger pour Windows 11 écrit en Rust.<br>
Dock, barre supérieure, recherche unifiée, centre de contrôle, notifications et vue des tâches.</p>

<p align="center">
  <a href="https://github.com/riadhkrir/hullk/actions/workflows/release.yml"><img src="https://img.shields.io/badge/build-GitHub%20Actions-7c8cff" alt="Build"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/riadhkrir/hullk?color=7c8cff" alt="Licence MIT"></a>
</p>

## Ce que ce fork ajoute / modifie

- **Interface 100 % en français** — Paramètres, Centre de contrôle, Recherche, Presse-papiers, Menu Alimentation, Étagère, Captures, Pipette, Météo, Notifications, Calendrier, Mises à jour et infobulles.
- **Date et heure complètes en français** — Format complet (ex. *Jeudi 31 décembre 2026*) affiché dans la même couleur que l’heure, et noms de jours/mois complets dans le calendrier.
- **Téléchargements & Corbeille dans le dock (façon macOS)** — Ancrés à droite du dock principal et séparés des applications par une fine ligne verticale :
  - **Téléchargements** : 1er clic ouvre un îlot flottant des 35 fichiers récents (aperçus, tailles, molette, ouverture directe) ; 2e clic ouvre le dossier dans l’Explorateur.
  - **Corbeille** : glisser-déposer envoie les fichiers dans la Corbeille Windows (annulable), clic gauche ouvre, clic droit ouvre/vide, point d’accent si non vide.
- **Apparition au « push » souris (façon macOS / GNOME)** — Quand le dock ou la barre est masqué, il faut appuyer la souris contre le bord (deltas bruts `WM_INPUT`) pour éviter les apparitions accidentelles.
- **Dock intelligent** — Se masque uniquement lorsqu’une fenêtre agrandie ou ouverte touche sa zone (`dodge_windows`).
- **Survol du dock épuré** — Léger zoom (+8 %) et élévation douce au survol sans rectangle de surbrillance.
- **Correctif raccourcis Windows** — `Win+V`, `Win+E`, `Win+D`, etc. n’ouvrent plus le menu de recherche Hull par erreur (`Win+R` reste celui de Windows).

Toutes les nouvelles options de comportement sont activables/désactivables dans **Paramètres Hull → Disposition** ou directement dans `hull.toml`. Téléchargement encore impossible tant que je n'ai pas fait plus de tests.
