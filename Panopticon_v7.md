# Panopticon — Document projet v7

> **Historique des versions**
> - v2 : architecture initiale, forçage EDID comme pilier de sécurité contre le mode étendu.
> - v3 (27 mars 2026) : intégration des résultats du test EDID sur Windows 11. Rééquilibrage de l'architecture : le forçage EDID passe de "mur" à "défaut confortable". La vérification croisée visuelle devient le pilier de détection. Roadmap mise à jour.
> - v4 (27 mars 2026) : prototype de vérification croisée visuelle réalisé et validé. Le hashing perceptuel (pHash/dHash) est abandonné au profit d'un **watermark spread-spectrum invisible**. Résultats : détection fiable après compression JPEG Q95 + resize, seuil à 100% du score calibré, zéro faux positif mesuré. Mise à jour de l'architecture, du dimensionnement et de la roadmap.
> - v5 (27 mars 2026) : **watermark dynamique** — le pattern change à chaque seconde. Dérivation cryptographique HMAC-SHA256 (imprévisible sans la master_key). L'attaque triviale "screenshot + plein écran" est neutralisée. Détection normalisée par l'image d'examen réelle (ratio parfait = 1.0, variance 0%, seuil 100% restauré). Script mis à jour vers `panopticon_v4.py`.
> - v6 (27 mars 2026) : **revue et durcissement.** Bug corrigé : `CALIBRATION_FLOOR` était à 0 dans le code (devait être 0.075). Seuil d'alerte abaissé de 100% à **98%** pour absorber la variance hardware réelle (MS2109 ≠ Pillow JPEG). Migration `np.random.RandomState` → `np.random.Generator` + `SeedSequence` (stabilité inter-versions NumPy). Cache de pré-calcul des scores parfaits (÷3 sur la charge temps réel du hub). Optimisation `apply_watermark` (np.repeat au lieu de PIL resize). Nouveau vecteur de menace documenté : **master_key en mémoire app** (piste : watermark injecté par le dongle hardware en Phase 2). Nouvelles couches de détection du mode étendu passif documentées : patterns de saisie corrélés, position souris, signal webcam. Risque adoption LMS remonté en priorité. Script mis à jour vers `panopticon_v6.py`.
> - v7 (27 mars 2026) : **détection du mode étendu côté app.** Nouvelle fonction `detect_display_mode()` : interroge l'OS (Windows CCD API `QueryDisplayConfig` + `EnumDisplayMonitors`) pour détecter miroir/étendu/single, nombre d'écrans, géométries. macOS : stub. L'info est remontée à chaque cycle de capture dans `live_monitor` avec alerte spécifique distincte de l'alerte watermark. Corrections : import `scipy.ndimage` déplacé en top-level, guard `ECRAN_EXTERNE` ajouté dans `live_monitor`, lecture epoch robustifiée (try/except), commentaire sur sel HKDF "v4", contradiction master_key clarifiée en §2.1. Bug doc corrigé : ligne dupliquée "App Tauri V0" fusionnée en §9. Script mis à jour vers `panopticon_v6.py`.
> - v8 (30 mars 2026) : **révision majeure de l'architecture dongle.** Abandon de la distinction Phase 1 / Phase 2 — le proto implémente l'architecture finale dès le départ avec des composants dev (Orange Pi + breakout ATECC608B + MS2109 off-the-shelf). Le PCB custom ne vient que pour miniaturiser, pas pour changer l'architecture. Trois changements fondamentaux : (1) **le MS2109 est branché sur le dongle, pas sur le PC** — le dongle possède le pipeline de capture, (2) **chaque frame est signée par l'ATECC608B** (SHA256 + ECDSA) — l'app ne peut plus substituer de frames forgées, (3) **la master_key est dérivée localement dans le dongle** (HKDF(session_secret, dongle_serial, session_id)) — la clé ne quitte jamais le hardware. L'app devient un relai opaque : elle transporte les messages chiffrés hub↔dongle sans les comprendre, reçoit les packed patterns slot par slot pour l'affichage, et fait suivre les frames signées au hub. L'injection du watermark dans le flux DP (Phase 2 de la v7) est abandonnée — complexité FPGA/ASIC disproportionnée. Revue de code app + hub réalisée : sandbox iframe exam, limite taille JPEG, GC sessions, bornage perfect_scores, re-sync time périodique, confirmation quit Ctrl+Shift+Q. **Principe directeur : rien n'est arrêté, tout est révisable si une meilleure piste émerge.**

---

## 0. État d'avancement

### Test EDID — réalisé (27 mars 2026)

**Setup :** laptop avec écran interne Sharp LQ150P1JX61 (SHP1577) + écran externe Acer VG271U (ACR0BDD), Windows 11. L'EDID de l'écran externe a été remplacé par celui de l'écran interne via Custom Resolution Utility (CRU) — simulation logicielle exacte de ce que le dongle ferait au niveau hardware.

**Résultats :**

1. **Le miroir par défaut fonctionne.** Quand l'EDID de l'externe est identique à celui de l'interne, Windows 11 bascule automatiquement en mode "Dupliquer ces affichages". L'écran apparaît comme "1|2" dans les paramètres. C'est le comportement espéré.

2. **Le mode étendu est rétablissable en deux clics.** Via Paramètres → Écran → "Étendre ces affichages". Aucun outil tiers, aucune compétence technique. N'importe quel étudiant peut le faire.

3. **Windows distingue les écrans par le port physique, pas par l'EDID.** Même avec un EDID cloné, Windows assigne des UID distincts (UID0 pour l'interne, UID1 pour l'externe). La commande `Get-CimInstance WmiMonitorID` montre que l'écran externe conserve son identifiant hardware original (`DISPLAY\ACR0BDD\...\UID1_0`) malgré l'EDID réécrit.

**Données brutes :**

EDID interne (Sharp SHP1577) :
```
00FFFFFFFFFFFF004D107715A111002224200104B5201578037D77AD5046AD260F
50530000000101010101010101010101010101010125D5C0A09080306030203A00
3DD31000001825D5C0A09080E06630203A003DD310000018000000FD001878CECE
370100000000000000000000FC004C5131353050314A5836310A20015C02030F00
E3058000E6060501736A0B
```

Résultat WmiMonitorID après clonage EDID, en mode étendu :
```
=== LQ150P1JX61 ===
Instance : DISPLAY\SHP1577\3&c3720fe&0&UID0_0   (interne)
Active   : True

=== VG271U M3 ===
Instance : DISPLAY\ACR0BDD\3&c3720fe&0&UID1_0   (externe, EDID cloné)
Active   : True
```

**Conséquence architecturale :** le forçage EDID ne peut pas être le pilier de sécurité contre le mode étendu. Il reste utile (miroir par défaut = l'étudiant passif est protégé), mais il est insuffisant contre un étudiant qui fait deux clics dans les paramètres d'affichage.

### Test watermark spread-spectrum — réalisé (27 mars 2026)

**Contexte :** la v3 prévoyait une vérification croisée visuelle par hashing perceptuel (pHash, dHash, aHash). Un prototype a démontré que cette approche génère trop de faux positifs : toute interaction légitime de l'étudiant (scroll, saisie, changement de question) modifie le hash et déclenche une alerte. L'approche a été abandonnée au profit d'un watermark spread-spectrum invisible.

**Principe :** l'app Panopticon injecte un watermark invisible dans le rendu plein écran. Le watermark est un pattern pseudo-aléatoire (+1/-1) étalé sur la totalité des pixels, à très faible amplitude (±6 niveaux de luminosité sur 0-255). Chaque pixel porte un micro-signal invisible à l'œil, mais la corrélation sur 518 400 pixels (960×540) fait émerger un signal fort. Le hub compare la capture avec le pattern attendu (déterministe, dérivé de la clé de session). Si le watermark est présent → l'app Panopticon est affichée en plein écran. Sinon → alerte.

**Setup de test :** même laptop + écran externe que le test EDID. Capture d'écran via la lib `mss` (simule la capture du dongle). Compression JPEG Q95 + resize à 960×540 (simule le pipeline dongle). Détection par moyenne brute du produit résidu × pattern (filtre passe-haut + corrélation).

**Résultats clés :**

1. **Le watermark survit à la compression.** Score de corrélation avec watermark (amplitude 6, Q95) : **+0.0857**. Sans watermark : **+0.0007**. Ratio signal/bruit : **85.7x**. Le signal est sans ambiguïté.

2. **Le watermark est invisible à l'œil.** Amplitude 6 = ±6 niveaux sur 0-255. Comparaison côte à côte entre image originale et image watermarkée : aucune différence perceptible. Il faut amplifier la différence x20 pour la rendre visible.

3. **Zéro faux positif mesuré.** Le curseur de souris (même agrandi au maximum) n'impacte pas le score. Aucune fluctuation observée en fonctionnement normal (image statique watermarkée affichée en plein écran).

4. **Détection proportionnelle à la surface couverte.** Une fenêtre couvrant N% de l'écran fait chuter le score de ~N%. Testé avec des fenêtres de 12% à 50% : détection systématique.

5. **Le seuil de détection est à 98%.** En fonctionnement normal (capture logicielle) le score est parfaitement stable à 1.0. Le seuil à 98% (plutôt que 100%) absorbe la variance introduite par le pipeline hardware réel (compression JPEG du MS2109, jitter temporel inter-slots, bruit capteur). Toute baisse sous 98% signifie qu'un élément étranger couvre le watermark. Ce seuil est paramétrable et sera ajusté après validation hardware.

6. **La calibration biaisée est détectable.** Un score plancher (0.075 pour amplitude 6, Q95) empêche un étudiant de calibrer avec une fenêtre déjà ouverte.

7. **Une mauvaise clé de session donne un score nul.** Le watermark d'une session ne corrèle pas avec le pattern d'une autre session (score +0.0021, soit du bruit).

**Données du balayage d'amplitude (JPEG Q95, 960×540) :**

| Amplitude | Score | Ratio signal/bruit | Visibilité |
|---|---|---|---|
| 1 | +0.0096 | 9.6x | invisible |
| 2 | +0.0203 | 20.3x | invisible |
| 3 | +0.0356 | 35.6x | invisible |
| 4 | +0.0495 | 49.5x | quasi-invisible |
| 5 | +0.0676 | 67.6x | quasi-invisible |
| 6 | +0.0857 | 85.7x | quasi-invisible |
| 8 | +0.1286 | 128.6x | léger |
| 10 | +0.1646 | 164.6x | léger |

**Paramètres retenus :** amplitude 6, JPEG Q95, 960×540, 1 capture/seconde, seuil **98%** (normalisé — en synthétique le ratio est 1.0000, mais la compression JPEG du MS2109 diffère de Pillow ; 98% absorbe cette variance sans sacrifier la sensibilité), plancher calibration 0.075.

**Scripts de test :** `panopticon_v6.py` (test synthétique, inspection visuelle, surveillance live). Disponible dans le repo.

### Watermark dynamique — réalisé (27 mars 2026)

**Contexte :** le watermark statique de la v4 utilise un pattern unique pour toute la session, dérivé de la clé de session. Un étudiant peut exploiter ceci trivialement : faire une capture d'écran de la page d'examen watermarkée, l'afficher en plein écran sur l'écran capturé (une simple visionneuse d'image suffit), et composer sur son écran principal. Le watermark statique est dans le screenshot → le score reste parfait → le hub ne détecte rien. Zéro compétence technique requise.

**Solution :** le watermark change à chaque slot temporel (1 seconde). Le pattern de chaque slot est dérivé par HMAC-SHA256(master_key, slot_index). La master_key est elle-même dérivée par HKDF-SHA256(server_secret, session_id). Sans la master_key, connaître l'algorithme ne permet pas de prédire le pattern d'un slot futur ou passé.

**Dérivation cryptographique :**

1. **HKDF-Extract :** `PRK = HMAC-SHA256(salt="panopticon-v4-wm-extract", IKM=server_secret:session_id)` — produit une clé pseudo-aléatoire 256 bits.
2. **HKDF-Expand :** `master_key = HMAC-SHA256(PRK, info="watermark-pattern-generation" || 0x01)` — 256 bits.
3. **Par slot :** `slot_seed = HMAC-SHA256(master_key, slot_index_be64)` — 32 bytes → 8 × uint32 → seed numpy → pattern ±1.

**Normalisation du score :** avec un watermark dynamique, chaque pattern interagit légèrement différemment avec le contenu de l'image d'examen (zones de contraste, compression JPEG). Le score brut varie de ~1-2% entre slots, ce qui empêche un seuil strict à 100%. Solution : le hub possède le sujet d'examen (il le distribue). Pour chaque slot, il calcule le score "parfait" en appliquant le même watermark sur l'examen, en simulant le pipeline dongle, et en détectant. Le ratio score_réel / score_parfait est exactement 1.0 quand tout est normal, indépendamment du slot. Variance mesurée : **0.00%**. Le seuil à 100% est restauré.

**Tolérance temporelle :** le hub teste le slot courant ± 1 (fenêtre de 3 secondes). Absorbe la dérive d'horloge app/hub, la latence WiFi, et le jitter de capture. En production, l'epoch de session est distribuée par le hub au handshake.

**Résultats du test synthétique :**

| Scénario | Ratio | Verdict |
|---|---|---|
| Plein écran, slot synchronisé | 1.0000 | ✅ OK |
| Plein écran, slot décalé +1 (tolérance) | 1.0000 | ✅ OK |
| **Screenshot du slot 50, hub au slot 52 (+2s)** | **0.0049** | **🔴 ALERTE** |
| **Screenshot du slot 50, hub au slot 55 (+5s)** | **0.0094** | **🔴 ALERTE** |
| **Screenshot du slot 50, hub au slot 60 (+10s)** | **0.0057** | **🔴 ALERTE** |
| Screenshot du slot 50, hub au slot 51 (+1s, dans tolérance) | 1.0000 | ✅ OK (by design) |
| Examen sans watermark | 0.0030 | 🔴 ALERTE |
| Écran noir | 0.0000 | 🔴 ALERTE |
| Examen + fenêtre 12% | 0.8702 | 🔴 ALERTE |
| Examen + fenêtre 50% | 0.5016 | 🔴 ALERTE |
| Watermark d'une autre session | 0.0031 | 🔴 ALERTE |

**Validation inter-slots :** corrélation croisée entre patterns de slots différents = bruit (< 0.003). Les patterns sont statistiquement indépendants — un pattern d'un slot ne donne aucune information sur un autre slot.

**Paramètres retenus (mis à jour) :** amplitude 6, JPEG Q95, 960×540, 1 capture/seconde, seuil **98%** (normalisé — marge pour variance hardware réelle), slot 1s, tolérance ±1, calibration 20 captures, plancher calibration 0.075, dérivation HKDF+HMAC-SHA256.

**Scripts de test :** `panopticon_v6.py` (test synthétique, inspection visuelle, surveillance live avec détection mode étendu, affichage dynamique plein écran). Remplace `panopticon_v5.py`.

### Ce qui reste à valider

- Le même test sur **macOS** (Apple Silicon). Le comportement du watermark devrait être identique (il est agnostique à l'OS), mais le pipeline de capture et le rendu écran peuvent différer.
- **Pipeline crypto ATECC608B + CH552** : communication I2C, ECDH challenge-response, signature ECDSA, génération de patterns. C'est le go/no-go de l'étape 1.
- **Robustesse du watermark à des contenus d'examen variés** : images, graphiques, zones sombres, zones très claires. Le spread-spectrum est théoriquement indépendant du contenu, et la normalisation par image réelle compense les variations, mais à confirmer empiriquement.
- **Test de charge hub** : valider la détection dynamique sur 50 flux simultanés (Pi 5) et 200 flux (NUC). Le coût est ~3× plus élevé qu'en statique (3 slots testés + score parfait par capture), optimisable par pré-calcul.
- **Test en conditions réelles** : 50 étudiants composant avec l'app Panopticon, interactions normales (scroll, saisie, changement de question), vérifier l'absence de faux positifs.
- **Provisioning des clés ATECC608B en batch** : script de provisioning pour injecter des clés privées uniques dans chaque dongle.

### Prochaine étape immédiate

**Valider le pipeline crypto ATECC608B + firmware CH552.** Commander un breakout ATECC608B (~8 €) + dev board CH552 (~3 €). Implémenter le challenge-response ECDH, la génération de patterns, et la signature de hash. C'est le go/no-go technique avant la commande du PCB final (~11 € de matériel proto).

---

## 1. Contexte et positionnement

Système de vérification visuelle pour examens sur ordinateur en salle surveillée (présentiel, BYOD). L'objectif n'est pas d'éliminer toute triche — c'est impossible et c'est une promesse malhonnête — mais d'offrir un niveau de garantie au moins équivalent à l'examen papier, tout en apportant les bénéfices du numérique : correction automatique, logistique simplifiée, accessibilité.

### Principe fondateur : le logiciel sur machine hostile est indéfendable

Toute solution purement logicielle sur une machine contrôlée par l'étudiant échoue. Site web → contournable (onglets, extensions, DevTools). Lockdown browser → vulnérable aux VMs, processus préalables, LLM locaux, DLL injection, simulation du client, accès réseau libre. Chaque couche de défense logicielle est contournable ou trop invasive.

**Conséquence architecturale stricte** : ce principe s'applique aussi à notre propre logiciel. L'app Panopticon tourne sur la même machine hostile. Tout ce qu'elle rapporte (scan de processus, état de la configuration écran, connectivité) est un **signal dégradé, pas une preuve**. L'architecture de sécurité repose uniquement sur ce que le hardware peut vérifier de manière physique. Tout le reste est du « best effort » qui augmente le coût de la triche sans le rendre impossible.

### Ce que le dongle garantit physiquement (v8)

Le dongle est une boîte de la taille d'une clé USB qui capture le signal HDMI réel (pas un screenshot). Ce que le dongle garantit :

- **Authentité de l'identité :** le dongle est authentifié par le hub via ECDH challenge-response. Impossible d'émuler un dongle sans la clé privée ATECC (injectée en usine, non extractible).
- **Capture vérifiée du signal vidéo réel :** le TC358743 reçoit le signal HDMI directement du GPU du PC. Aucun contenu logiciel ne peut être injecté entre le GPU et la capture — seul ce que le GPU envoie est capturé. Le watermark rendu par l'app est affiché à l'écran et aussi capturé par le matériel du dongle. S'il y a incohérence entre l'écran et la capture, le watermark ne corèle pas → alerte.
- **Intégrité signée des captures :** chaque frame capturée est signée par l'ATECC608B (SHA256 + ECDSA). Le hub rejette toute frame non signée ou mal signée.

Ce que le dongle **ne peut pas** prouver :

- Que l'écran capturé est le seul écran actif (mode étendu possible).
- Que l'étudiant n'a pas un second dispositif.
- Qu'aucun processus interdit ne tourne.
- Qui a physiquement composé l'examen (face matching non implémenté — surveillance humaine requise).

La proposition de valeur est donc : **capture vérifiée du signal GPU réel + vérification visuelle continue de l'écran d'examen, alimentant un surveillant humain**, et non pas « système anti-triche complet ».

---

## 2. Architecture

### 2.1 Dongle USB-C — ancrage hardware

**Fonction principale.** Se présente comme un écran externe via DisplayPort Alt Mode. Capture le signal GPU (ce qui est réellement affiché), le compresse et le transmet à l'app via le canal USB data. Deux canaux dans un seul câble USB-C : DisplayPort (capture vidéo) + USB data (communication app).

#### Défense contre le mode étendu — architecture révisée (v4)

Le mode étendu reste la faille existentielle. Un étudiant en mode étendu affiche l'examen sur l'écran capturé et un LLM sur l'écran interne du laptop — cette attaque ne demande aucune compétence technique.

**Le test EDID (mars 2026) a démontré que le forçage EDID seul est insuffisant.** Windows 11 permet le mode étendu en deux clics même quand les deux écrans ont un EDID identique, car l'OS distingue les écrans par leur port physique (UID), pas par leur EDID.

**Le prototype de vérification croisée (mars 2026) a validé le watermark spread-spectrum** comme mécanisme de détection principal. Le hashing perceptuel (pHash/dHash) a été testé et abandonné : il génère des faux positifs dès que l'étudiant interagit avec l'examen (scroll, saisie). Le watermark spread-spectrum est indépendant du contenu et ne produit aucun faux positif mesuré.

**Architecture de défense en trois couches :**

**Couche 1 — Forçage EDID (défaut confortable, pas un mur).** Le dongle clone l'EDID de l'écran interne. Windows bascule en miroir par défaut. L'étudiant passif (qui ne touche pas aux paramètres) est automatiquement en miroir. Ce n'est plus présenté comme un blocage, mais comme un défaut favorable qui couvre la majorité des étudiants.

**Couche 2 — Watermark spread-spectrum dynamique (pilier de détection, validé).** C'est le mécanisme central. Le principe :

- L'app Panopticon affiche l'examen en **plein écran exclusif** avec un watermark invisible intégré au rendu. Le watermark est un pattern pseudo-aléatoire (±1/-1) étalé sur la totalité des pixels, à amplitude ±6 niveaux de luminosité — invisible à l'œil nu. **Le pattern change à chaque seconde** (slot temporel). Chaque pattern est dérivé par HMAC-SHA256(master_key, slot_index) — imprévisible sans la master_key.
- Le dongle capture le signal GPU réel (1 image/seconde, 960×540, JPEG Q95) et transmet les captures au hub via l'app.
- Le hub connaît la master_key de session et régénère le pattern attendu pour le slot courant. Il calcule la corrélation entre la capture et le pattern, **normalisée par le score parfait** calculé sur l'image d'examen réelle. Ratio attendu : 1.0000. Bruit de fond (sans watermark) : ~0.003. Toute baisse = alerte.
- **Calibration au handshake :** au lancement de la session, avant que l'examen ne commence, le hub effectue 20 captures de l'écran d'attente watermarké en plein écran (chaque capture a un pattern différent). Le ratio minimum est le score de référence. Si le ratio est inférieur au plancher, la calibration échoue — quelque chose interfère déjà.
- **Seuil de détection : 98% du score de référence.** Grâce à la normalisation par l'image d'examen réelle, le ratio est exactement 1.0 pour tous les slots en fonctionnement normal en capture logicielle (variance 0.00%). Le seuil à 98% absorbe la variance attendue en capture hardware (MS2109). Toute baisse sous 98% signifie qu'un élément étranger couvre le watermark.

**Pourquoi le watermark est dynamique :** avec un watermark statique, un étudiant peut faire une capture d'écran de l'examen watermarké, l'afficher en plein écran, et composer sur son écran principal — le hub ne détecte rien. Avec un watermark dynamique, le screenshot porte le pattern de la seconde T. À T+2, le hub attend un nouveau pattern, corrèle avec l'ancien → ratio ~0 → alerte immédiate. L'attaque triviale "screenshot + plein écran" est neutralisée.

**Pourquoi ça marche contre le mode étendu :** en mode étendu, l'étudiant affiche l'examen sur l'écran capturé par le dongle. S'il ouvre quoi que ce soit (LLM, navigateur, notes) sur l'écran capturé, même une petite fenêtre dans un coin, elle couvre des pixels watermarkés et le score chute → alerte immédiate. S'il n'affiche rien d'autre sur l'écran capturé et utilise l'écran interne pour tricher, c'est détectable par les signaux soft (couche 3) et visuellement par le surveillant (l'étudiant regarde l'écran interne, pas l'externe).

**Attaque résiduelle :** l'étudiant reproduit le watermark dynamique sur un écran séparé en temps réel. Cela nécessite d'extraire la master_key et de régénérer le pattern du slot courant — ce qui suppose un reverse engineering du protocole dongle-hub et l'accès à la master_key, compétence très élevée. La master_key est dérivée du secret serveur (jamais exposé à l'app) et de l'identifiant de session (unique par examen). **Elle est transmise à l'app au handshake** (via le dongle) pour que l'app puisse appliquer le watermark au rendu — c'est une vulnérabilité connue (voir ci-dessous et §3 "master_key en mémoire app").

### Vulnérabilité connue (v8) : master_key en mémoire app

**Statut :** résidu accepté en v8 pour simplifier l'architecture. La master_key est transmise à l'app au handshake pour que l'app puisse dériver les patterns du watermark localement (sans dépendre de la synchronisation temps réel avec le dongle). Risque : un attaquant avec un debugger attaché au processus peut extraire la clé de la mémoire de l'app et prédire tous les patterns passés/futurs de la session.

**Mitigations proposées** : obfuscation du binaire (code signing + anti-debug), stockage de la clé dans la heap avec zero-ing après utilisation, détection d'anti-debug (refuse de s'exécuter si debugger détecté). Ces mitigations augmentent significativement le coût de l'attaque sans l'éliminer complètement.

**Alternative (v9, rejétée pour complexité)** : la clé ne quitte jamais l'ATECC608B du dongle. L'app reçoit seulement le pattern du slot courant (tableau de bits, ~256 bytes/s). Le dongle pousse les patterns à chaque seconde. Avantage : aucune clé à extraire. Inconvénients : (1) dépendance hardware stricte en temps réel, (2) latence réseau entre le dongle et l'app → fallback logiciel complexe, (3) augmente la complexité du firmware du dongle (SoC ARM + OS temps réel), (4) test de charge plus difficile. **La v9 a été rejetée** — on conserve v8 (accepter le résidu maîtrisé plutôt que complexifier le système).

**Couche 3 — Signaux soft (best effort, pas fiable).** L'app rapporte l'état de la configuration écran (nombre d'écrans détectés, mode miroir/étendu) **à chaque cycle de capture** via `detect_display_mode()`. Sur Windows, la détection utilise l'API CCD (`QueryDisplayConfig`) qui retourne la topologie autoritaire (INTERNAL/CLONE/EXTEND/EXTERNAL), complétée par `EnumDisplayMonitors` pour les géométries. macOS : à implémenter (CoreGraphics `CGDisplayMirrorsDisplay`). Ce signal est traité comme indicatif car l'app est sur machine hostile et peut être patchée. Mais combiné aux couches 1 et 2, il ajoute un facteur de corrélation. **En pratique, il filtre ~95% des étudiants** : patcher un binaire Tauri pour mentir sur la topologie d'affichage est significativement plus technique que deux clics dans les paramètres Windows.

**Latence de détection : ~1 seconde.** Capture toutes les secondes → hub détecte la chute de score → alerte. Largement sous le budget initial de 2 secondes.

#### Fallback matériel et attaques physiques

- Fallback HDMI : pour les PC sans DP Alt Mode (voir section 5 — Compatibilité), un adaptateur HDMI + câble USB séparé est nécessaire. C'est un mode dégradé accepté, pas la cible principale.
- Interposition physique (splitter HDMI, hub USB, dongle modifié) : le dongle intègre une authentification cryptographique avec le hub et le serveur. Un dongle non authentifié ou un signal relayé via un splitter (qui modifie les métadonnées HDCP/EDID) est détecté. Le boîtier du dongle est scellé (vis inviolables ou soudure ultrasonique) pour rendre le remplacement détectable visuellement par le surveillant.

#### Architecture dongle révisée (v8) — proto = archi finale

> **Principe directeur :** un dongle = USB-C ou HDMI (selon laptop) + capture vidéo embarquée (TC358743) + SBC ARM (RPi Zero 2W ou équivalent) + puce crypto (ATECC608B). Le proto implémente l'archi finale. Le PCB ne vient que pour miniaturiser et ajouter USB-C DP Alt Mode en entrée.

**Composants clés du dongle :**

- **SoC ARM (Raspberry Pi Zero 2W en proto, ~15 €).** Quad-core Cortex-A53, 512 Mo RAM, connecteur CSI-2 natif (capture vidéo), USB OTG, GPIO I2C. Élimine le problème dual USB host+device de la v6 : TC358743 sur CSI (dédié) + dongle en USB device (seul port USB).
- **TC358743 (bridge HDMI→CSI, ~20-25 € en breakout C790).** Capture le signal HDMI directement du GPU. Sortie MIPI CSI-2 native vers le SoC. Driver mainline Linux (V4L2). Latence très faible. Pas de dual-USB.
- **ATECC608B (puce crypto I2C, ~0.50 $ le chip SOIC-8, ~5 € breakout).** Stocke la clé privée (non extractible). Signe chaque frame capturée (SHA256 + ECDSA). Challenge-response ECDH pour l'authentification avec le hub.
- **Connectique.** Proto : HDMI femelle (via C790) + micro-USB OTG vers PC. PCB final : USB-C DP Alt Mode natif (PS8743 mux + PS176/IT6505 DP→HDMI) + USB-C OTG, élimine l'adaptateur côté étudiant pour 70% du parc (USB-C). Fallback HDMI en PCB v2 si budget.

**BOM proto (~65-75 €) :**
- RPi Zero 2W : ~15 €
- Breakout C790 (TC358743) : ~20-25 €
- Breakout ATECC608B : ~5 €
- Câbles FFC, USB, alimentation : ~5 €
- Boîtier plastique : ~5 €
- Passifs + varia : ~5 €

**BOM PCB final (estimé ~25-30 € en composants, ~50-70 € assemblé petit volume, viser ~15-20 € en grande série) :**
- BCM2710 (ou Rockchip RK3566 en composant discret) : ~8-12 €
- TC358743 + PS8743 + PS176 (bridge DP→HDMI→CSI) : ~10-12 €
- ATECC608C : ~1 €
- Passifs, USB-C, connecteurs : ~2-3 €
- PCB 4-6 couches : ~2-3 €
- Assemblage SMT : ~10-15 € en série de 100+

**Trois fonctions du dongle (identique v8 → v8.5) :**

1. **Authentification avec le hub.** Challenge-response ECDH via l'ATECC608B. La clé privée ne quitte jamais le chip. Un canal chiffré est établi. L'app relaye les messages sans les comprendre.

2. **Capture + signature.** Le TC358743 reçoit le signal HDMI (ce que le GPU envoie réellement). Le SoC compresse en JPEG et signe le hash de la frame avec l'ATECC608B. Le hub reçoit `{jpeg, signature}` et vérifie que la signature est valide pour ce hash. Aucune frame non signée n'est acceptée. Aucune substitution possible après la capture.

3. **Génération des watermark patterns.** Le SoC du dongle reçoit le `session_secret` du hub via le canal chiffré ECDH. Il dérive les patterns du slot courant : `pattern = HMAC-SHA256(master_key, slot_index)` où `master_key = HKDF-SHA256(session_secret, dongle_serial, session_id)`. Chaque slot (1 seconde), il pousse le packed pattern (tableau de bits) à l'app via USB pour affichage. L'app applique le watermark au rendu de l'examen. Le hub connaît aussi la master_key (il l'a dérivée) et régénère le pattern attendu pour vérifier que le watermark est bien là.

**Flux :**
```
GPU envoie HDMI → TC358743 capture → SoC compresse JPEG
                                       ↓ signe avec ATECC608B
                                       SHA256(jpeg) + ECDSA signature
                                       ↓ transmet à l'app via USB
App affiche examen en plein écran + watermark du slot courant
                                       ↓ transmet aux captures au hub via WiFi
Hub vérifie : (1) signature valide ? (2) watermark présent et correct pour ce slot ?
```

**Ce que ça ferme :**
| Vecteur d'attaque | Statut v8 |
|---|---|
| Injection de contenu entre GPU et capture | **Fermé.** Le TC358743 capture le signal HDMI brut du GPU — rien ne peut être injecté après. |
| Substitution de frames | **Fermé.** Chaque frame est signée. Toute modification du JPEG invalide la signature. |
| Prédiction des watermarks futurs | **Fermé.** La master_key n'est jamais transmise à l'app. L'app reçoit le pattern du slot courant. Sans la clé, impossible de prédire le prochain pattern. |
| Extraction de la clé crypto | **Fermé.** ATECC608B ne sort que des résultats (signature), jamais les clés. |

**Résidus importants (identiques v7 et inévitables en hardware passif) :**
| Vecteur | Mitigations |
|---|---|
| Mode étendu (écran interne pour tricher, écran capturé pour examen) | Watermark détectable (fenêtre visible → score chute) + signaux soft (mode détecté par l'app) + surveillance humaine (l'étudiant regarde l'écran interne). |
| Dongle débranché en cours d'examen | App stocke les captures localement, resync au reconnexion (détectable dans les logs). Hub reçoit zéro frame → alerte. |
| Second appareil physique | Relève de la surveillance en salle (identique examen papier). |

**PCB final ciblé :**
- Dimensions : ~100×50 mm (adaptateur USB-C/HDMI classique, se glisse entre le laptop et un écran externe)
- USB-C en entrée (DP Alt Mode) + USB-C OTG vers PC (ou micro-USB proto)
- Forçage EDID pour mode miroir par défaut
- LED status (authentification, capture active, erreur)
- Boîtier blindé (vis inviolables ou soudure)

### 2.2 App dédiée (Tauri) — relai + affichage watermark

L'app tourne sur la machine de l'étudiant. **Tout ce qu'elle rapporte (signaux soft) est traité comme un signal de confiance faible** par le backend. Mais sa fonction principale — afficher le watermark — est critiques pour la détection.

**Fonctions :**

- **Affiche l'examen en plein écran exclusif** avec le watermark spread-spectrum dynamique intégré au rendu. Le pattern du slot courant est reçu du dongle via USB (~256 bytes/seconde, optimisé). L'app l'applique directement au rendu (overlay ou blend mode selon la perf). **Le pattern change toutes les secondes**, imprévisible sans la master_key du dongle.
- **Relaye les frames capturées du dongle vers le hub** via le réseau WiFi. Les frames sont déjà signées par le dongle — l'app les transmet intégralement sans modification.
- Envoie l'EDID de l'écran interne au dongle au branchement (force le miroir par défaut).
- Scan de processus minimal : liste noire locale, booléen conforme/non conforme remonté au serveur. Signal purement indicatif.
- Tentative de détection du tethering (interface réseau inattendue). Signal faible.
- Détection du mode étendu / topologie écran (CCD API Windows + EnumDisplayMonitors).
- Blocage Alt+Tab et captures d'écran. Contournable, mais augmente le coût de la triche.
- Gel de l'examen si perte de connexion WiFi.

**Ce que l'app ne garantit pas**, et le backend le sait :

- Le scan de processus est contournable (binaire renommé, port non standard).
- Le blocage Alt+Tab est contournable (hook système, accessibilité).
- La détection de tethering est contournable (VPN, interface masquée).
- La détection du mode étendu est contournable (app patchée).
- L'app elle-même peut être patchée (Tauri = WebView + code web inspectable). Un binaire modifié peut rapporter « tout va bien » en permanence.
- **Le watermark est rendu par l'app**, donc une app patchée pourrait ne pas l'appliquer. **Mais le dongle ne transmet alors plus rien**, et l'examen devient impossible à afficher. De plus, le hub détecte immédiatement l'absence de watermark (score = 0).

**Mitigation du patching :** signature de l'exécutable vérifiée par le dongle au branchement (le dongle vérifie le hash de l'app via le canal USB). Un dongle qui ne reconnaît pas l'app refuse la session et coupe les patterns. Cela n'empêche pas un reverse engineer déterminé, mais rend l'attaque extrêmement coûteuse (reverse le firmware du dongle + le firmware du SoC ARM + signe les modifications avec la clé privée ATECC).

~5 MB, moteur de rendu natif. Cibles V1 : Windows + macOS.

### 2.3 Hub en salle — analyse locale et réseau résilient

**Principe : l'analyse se fait en salle, pas dans le cloud.** Les captures d'écran ne quittent jamais la salle sauf en cas d'alerte. Le hub reçoit les flux des apps, exécute l'analyse algorithmique localement, et ne remonte vers le cloud que les métadonnées, les alertes (avec image associée), et un thumbnail basse fréquence pour le dashboard surveillant.

**Pourquoi l'analyse locale :**

- **Bande passante.** Le flux local (app → hub en WiFi) est de ~120 Ko/s par étudiant en JPEG Q95. Le trafic vers le cloud est réduit à quelques centaines de kbps (thumbnails + métadonnées). Le système est viable même sur une connexion institutionnelle médiocre.
- **Latence de détection.** L'analyse est locale : le délai entre « l'étudiant ouvre une fenêtre suspecte » et « l'alerte apparaît » est de ~1 seconde. Gain fonctionnel direct pour le surveillant.
- **Résilience.** Si la connexion internet tombe, l'analyse continue. Le hub stocke les alertes et les pousse quand la connectivité revient. L'examen n'est jamais dégradé côté détection — seulement côté dashboard distant.
- **RGPD.** Les captures sont traitées sur un équipement physiquement dans l'enceinte de l'institution. Pas de transfert de flux vidéo vers un sous-traitant cloud. Ça simplifie l'AIPD et renforce l'argument de proportionnalité.

**Matériel hub — dimensionnement révisé (v4) :**

La détection par watermark spread-spectrum dynamique coûte ~100-150 ms par image sur Pi 5 sans cache (3 patterns testés par capture pour la tolérance ±1 slot, plus le calcul du score parfait de normalisation). **Avec le cache de scores parfaits (`PerfectScoreCache`), le coût tombe à ~50 ms/image** (seule la corrélation avec la capture reste à calculer — les scores parfaits sont pré-calculés en arrière-plan).

- **Option A — Raspberry Pi 5 (~80 €).** 50 étudiants à 1 image/seconde = 50 images/s. Charge CPU avec cache : ~30-40% sur 4 cœurs en parallèle. Confortable. Maximum recommandé : 80 étudiants (vs 60 sans cache).
- **Option B — Mini-PC type Intel NUC (~150 €).** 200+ étudiants à 1 image/seconde sans problème (~15-20% CPU avec cache). Recommandé pour les amphis de 100+.
- Un hub par salle, pas un hub par étudiant — le surcoût est absorbable.

**Analyse locale exécutée par le hub :**

- **Détection du watermark spread-spectrum dynamique (mécanisme principal v5)** : le hub connaît la master_key de session et régénère le pattern attendu pour le slot courant (±1 tolérance). Il calcule la corrélation avec chaque capture reçue, **normalisée par le score parfait** calculé sur l'image d'examen réelle. Ratio < 1.0 → alerte immédiate. C'est le seul mécanisme dont la fiabilité est prouvée par hardware. Le watermark dynamique neutralise en plus l'attaque par screenshot statique.
- Diff inter-frames : détection de changement brutal d'application ou de contenu non lié à l'examen. Signal complémentaire.
- Patterns de saisie : rythme de frappe, pauses anormalement longues suivies de réponses complètes (signature copier-coller depuis une source externe). Signal complémentaire.

**Ce qui remonte vers le cloud :**

- Métadonnées de session (horodatages, événements, alertes) — flux continu, très léger.
- Images d'alerte — ponctuel, quelques dizaines de Ko par événement.
- Thumbnail basse fréquence (1 image/30s par étudiant, résolution très réduite ~320×180) — pour alimenter la mosaïque du dashboard surveillant.
- Corrélation inter-salles déléguée au cloud (réponses identiques entre étudiants de salles différentes sur le même examen).

**Architecture réseau :**

- **Points d'accès WiFi professionnels** (type Ubiquiti UniFi, TP-Link Omada) dédiés à la salle d'examen. Dimensionnement : 1 AP pour 25-30 étudiants, 2 AP minimum par salle pour redondance. SSID dédié Panopticon.
- **Le hub** fait office de passerelle filtrante (proxy/firewall : seul le trafic vers le backend Panopticon passe, tout le reste bloqué), de coordinateur de session, et de moteur d'analyse. Connecté au réseau institution via Ethernet.
- **Failover** : en cas de panne internet, le hub continue l'analyse et stocke les alertes localement. En cas de panne du hub lui-même, l'app passe en mode dégradé : stockage local des captures + sync ultérieur. L'examen n'est pas interrompu.
- **Alternative VLAN** : dans les institutions disposant d'une infrastructure réseau gérée, le filtrage peut être délégué à un VLAN dédié. Le hub Panopticon se concentre alors uniquement sur l'analyse et la coordination de session.

**Dimensionnement bande passante (révisé v4) :**

Deux flux à dimensionner : le flux local (app → hub) et le flux montant (hub → cloud).

| Flux | Paramètre | Valeur | Budget réseau |
|---|---|---|---|
| **App → Hub (WiFi local)** | 960×540, JPEG Q95, 1 img/s | ~120 Ko/s par étudiant | ~48 Mbps pour 50 étudiants (WiFi local, confortable) |
| **Hub → Cloud (Ethernet montant)** | Thumbnails 320×180, 1 img/30s + métadonnées + alertes | ~1 Ko/s par étudiant en régime normal | ~400 kbps pour 50 étudiants (négligeable) |

Le goulot d'étranglement réseau (la connexion internet institutionnelle) est quasiment éliminé comme contrainte. Le flux local en Q95 est plus lourd qu'en Q60 (×8) mais reste largement dans le budget WiFi 6 (~200 Mbps réels). Le choix du Q95 est justifié : le flux reste en local (WiFi salle → hub, rien ne quitte la salle) et la qualité supérieure préserve bien mieux le watermark, ce qui permet une amplitude plus faible (plus invisible) à ratio signal/bruit équivalent.

### 2.4 Cloud — coordination et dashboard

Le cloud n'est plus le moteur d'analyse. C'est une couche mince de coordination, de visualisation et de persistance. Hébergement UE, idéalement hébergeur européen qualifié SecNumCloud (OVHcloud, Scaleway, Outscale) plutôt qu'hyperscalers soumis au Cloud Act.

**Fonctions cloud :**

- **Dashboard surveillant** : interface web accessible depuis n'importe quel appareil (tablette du surveillant, poste de supervision). Affiche la mosaïque des thumbnails remontés par les hubs, les alertes triées par niveau de suspicion, et l'état de chaque session. L'IA est un outil de triage, jamais de décision. Le surveillant décide de l'action (avertissement, constat, rien).
- **Coordination multi-salles** : corrélation entre étudiants de salles différentes passant le même examen (réponses identiques soumises dans une fenêtre temporelle suspecte). C'est la seule analyse que le hub local ne peut pas faire seul.
- **Gestion des sessions et authentification** : création d'examen, association étudiants/dongles, authentification des hubs et des dongles. **Distribution des master_keys de session** pour le watermark dynamique (une master_key unique par examen, dérivée du secret serveur et de l'identifiant de session, transmise au hub avant la session, puis de hub à app via le dongle au handshake).
- **Persistance des alertes** : stockage des images d'alerte et des métadonnées pour la procédure disciplinaire éventuelle.
- **Distribution des examens** : le contenu des examens est poussé vers les hubs avant la session. Le hub les sert aux apps localement, réduisant encore la dépendance à la connexion internet pendant l'examen.

**Pas de stockage intégral des captures.** Les captures pleine résolution ne quittent jamais le hub. Seuls sont conservés côté cloud :

- Métadonnées de session (horodatages, événements, alertes).
- Images liées à une alerte (poussées par le hub au moment de l'alerte).
- Thumbnails basse résolution (non conservés au-delà de la session — usage temps réel uniquement).

---

## 3. Modèle de menaces réaliste (révisé v6)

### Failles contre lesquelles Panopticon protège

| Menace | Mécanisme de détection |
|---|---|
| Naviguer vers un site tiers pendant l'examen | Le site couvre le watermark → chute du score de corrélation → alerte immédiate. |
| Ouvrir un LLM dans un autre onglet/fenêtre sur le même écran | La fenêtre couvre le watermark → chute du score → alerte. |
| Utiliser DevTools ou extensions navigateur | App dédiée (pas de navigateur) + watermark couvre 100% de l'écran. |
| Partager ses réponses par écran partagé/streaming | Le contenu de l'écran est surveillé, le réseau est filtré. |
| **Mode étendu (LLM sur écran interne, examen sur écran capturé)** | **Si l'étudiant ouvre quoi que ce soit sur l'écran capturé : le watermark est partiellement couvert → alerte. Si l'étudiant n'ouvre rien sur l'écran capturé : le watermark est intact, mais le mode étendu est détectable par les signaux soft (couche 3) et visuellement par le surveillant (l'étudiant regarde l'écran interne).** |
| **Petite fenêtre dans un coin (~12% de l'écran)** | **Détectée. Le score chute proportionnellement à la surface couverte. Seuil à 98% → même une petite fenêtre (~2% de l'écran) déclenche l'alerte.** |
| **Screenshot de l'examen watermarké affiché en statique** | **Le watermark dynamique change chaque seconde. Un screenshot porte le pattern de la seconde T. À T+2 le hub attend un nouveau pattern → ratio ~0 → alerte immédiate. L'attaque triviale la plus dangereuse (zéro compétence, zéro outil) est neutralisée.** |

### Failles dont le coût est significativement augmenté

| Menace | Barrière introduite | Résidu |
|---|---|---|
| Mode étendu avec examen affiché sur l'écran capturé, LLM sur l'écran interne | EDID miroir par défaut + signaux soft + surveillance humaine + **signaux comportementaux (v6)** | L'étudiant ne touche pas à l'écran capturé → watermark intact. Mais le comportement est détectable par : (1) le surveillant (regard vers l'écran interne), (2) **patterns de saisie** (alternance consulter/taper avec pauses anormales — signature copy-paste depuis l'autre écran), (3) **position souris** (en mode étendu l'étudiant travaille sur l'écran interne — la souris n'est jamais sur l'écran externe pendant les phases de saisie, signal fort), (4) **signal webcam** si disponible (direction du regard — pas du eye-tracking, juste "regarde-t-il devant l'écran capturé ?"). Chaque signal est faible seul mais la corrélation multi-signaux est discriminante. Compétence requise : faible. **C'est le résidu le plus sérieux du système.** |
| App patchée ne rendant pas le watermark | Le dongle génère le pattern → l'app doit l'afficher pour que le hub valide. Calibration échoue (score < plancher 0.075) si watermark absent. | Contournable par RE du protocole dongle — compétence élevée. |
| App patchée rapportant de faux résultats (signaux soft) | Watermark vérifié par le hub (indépendant de l'app) + frames signées par dongle. | Contournable par RE du protocole dongle — compétence élevée. |
| Reproduction du watermark d'un autre étudiant | Le pattern est dérivé de la clé privée ATECC du dongle (non extractible). | Nécessite la clé privée d'un autre dongle — physiquement impossible sans attaque hardware sur le chip. |
| **Extraction de la master_key depuis la mémoire de l'app (v6, résidu v8)** | La master_key est transmise à l'app au handshake pour que l'app puisse régénérer le watermark localement. | Attaque par debugger sur l'app en exécution. Mitigations : obfuscation du code, anti-debug. Compétence requise : élevée. **C'est un résidu connu de l'architecture v8** — accepté pour simplifier la détection sans dépendre de la synchronisation hardware. |
| Substitution de frames après capture | Le dongle signe chaque frame avec la clé privée ATECC. Le hub vérifie la signature. | Nécessite d'accéder physiquement au flux HDMI ou au firmware du dongle pour injecter un frame forgé signée. Compétence requise : très élevée. |
| Processus interdit (LLM local) | Scan app + réseau filtré (pas d'accès API externe) | LLM 100 % local + binaire renommé — compétence moyenne mais setup préalable. |
| Tethering 4G/5G | Détection interface réseau par l'app | App patchée ou VPN — retour au problème machine hostile. |

### Failles hors périmètre (= existent aussi en examen papier)

- Second appareil physique caché (téléphone sous la table, oreillette Bluetooth).
- Collaboration orale entre voisins.
- Notes papier dissimulées.
- Regard sur l'écran du voisin.

**Panopticon ne prétend pas résoudre ces failles.** Elles relèvent de la surveillance humaine en salle, comme en examen papier. Le système est un complément au surveillant, pas un remplacement.

---

## 4. Conformité RGPD — contraintes d'architecture

**Base légale :** mission d'intérêt public (établissements publics) ou exécution du contrat d'inscription (établissements privés). Pas de consentement — le consentement ne peut pas être libre dans une relation étudiant/institution.

**Minimisation intégrée :**

- Captures écran traitées localement sur le hub en salle, non stockées sauf alerte. Les captures pleine résolution ne quittent jamais l'enceinte de l'institution.
- Seuls remontent vers le cloud : métadonnées, alertes avec image associée, thumbnails basse résolution éphémères. Le flux de données personnelles vers le sous-traitant cloud est minimal.
- Scan de processus local uniquement. Seul un booléen conforme/non conforme remonte au serveur. Aucun inventaire logiciel transmis.
- Résolution de capture réduite (960×540) — suffisante pour détecter une anomalie, insuffisante pour lire le détail du contenu personnel.
- **Le watermark ne contient aucune donnée personnelle.** C'est un pattern pseudo-aléatoire dérivé d'une master_key de session par HMAC-SHA256. Il ne permet pas d'identifier l'étudiant. Seul le hub connaît l'association master_key ↔ session ↔ étudiant.

**Aucune décision automatisée** (conformité article 22 RGPD). L'IA produit des alertes. Le surveillant humain décide. Les étudiants ne sont jamais sanctionnés sur la base d'une sortie algorithmique seule.

**Durées de conservation :**

- Métadonnées de session : supprimées 2 mois après publication des résultats (couverture période de recours).
- Images d'alertes : supprimées à la clôture de la procédure disciplinaire, ou immédiatement si aucune procédure n'est ouverte dans les 2 mois.

**AIPD** (Analyse d'Impact relative à la Protection des Données) obligatoire avant tout déploiement. Panopticon fournit un template pré-rempli aux institutions clientes couvrant : finalités, base légale, flux de données, mesures techniques, analyse de proportionnalité.

**Hébergement :** traitement primaire local (hub en salle, sous responsabilité de l'institution). Cloud UE exclusivement pour la coordination et le stockage des alertes, prestataire hors périmètre Cloud Act (SecNumCloud ou équivalent).

---

## 5. Compatibilité et fallback (v8)

### Cible principale : USB-C DP Alt Mode (70% du parc)

Le proto utilise HDMI + micro-USB. Le PCB final (v8.5+) cible **USB-C avec DP Alt Mode native** en entrée (PS8743 mux + PS176/IT6505 DP→HDMI → TC358743). Ça supprime l'adaptateur côté étudiant pour la majorité du parc laptop moderne (USB-C). Estimation : **70% de compatibilité sans adaptateur additionnel**.

**Parc ESSEC spécifiquement :**
- Macbooks (100% USB-C DP Alt Mode) ✓
- Dell XPS (USB-C DP Alt Mode) ✓
- Lenovo ThinkPad (modèles récents, USB-C) ✓
- ASUS / HP (USB-C disponible sur ~60% des modèles) ~60%
- Surface Laptop (Surface Connect — fallback HDMI requis) ✗
- Appareils avec USB-A seul (anciens) ✗

### Fallback HDMI pour 30% incompatibles

Étudiants avec USB-A seul ou Surface Connect : adaptateur HDMI (~8-12 €) fourni. Câble USB séparé pour l'alimentation du dongle sur certains appareils (si la source HDMI ne fournit pas assez de courant au TC358743).

**Coût logistique accepté** pour couvrir 100% du parc (70% sans adaptateur + 30% avec adaptateur).

### Exigences minimales (v8)

- **Entrée vidéo :** USB-C DP Alt Mode (natif proto) OU HDMI + micro-USB (fallback via adaptateur)
- **Sortie PC :** USB OTG (micro-USB en proto, USB-C en PCB final) pour la communication avec l'app
- **Software :** l'app Tauri (Windows + macOS). Droits de capture d'écran requis (GDI/CGImage). Accès USB requis pour communiquer avec le dongle.
- **Réseau :** WiFi 2.4/5 GHz pour joindre l'AP de la salle d'examen.
- **Batterie :** la majorité du parc supportera l'alimentation depuis la source HDMI (DP Alt Mode = USB PD sur certains ports). Sinon fallback micro-USB vers le PC.

### Incompatibilités inévitables

- **Appareils sans DP Alt Mode, sans HDMI natif ET sans port USB libre** (ex : certains ultrathin avec USB-C seul et hub Thunderbolt obligatoire). Estimation : <2% du parc étudiant. Solution : prêt d'un laptop ESSEC.
- **Tablettes / iPads.** Pas de soutien (pas le segment cible Panopticon).

---

## 6. Logistique physique

### Le problème

La logistique des dongles est un risque commercial au moins aussi important que les risques techniques. Distribuer, vérifier, récupérer 200 dongles par session d'examen est une opération non triviale.

### Protocole opérationnel cible

**Avant l'examen (J-10) :**

- L'étudiant télécharge l'app et exécute le diagnostic de compatibilité.
- Résultat transmis à l'administration. Les étudiants incompatibles sont identifiés et orientés vers le pool de prêt.

**Le jour J :**

- Les dongles sont pré-positionnés sur les tables (comme une feuille d'examen), attachés par un câble de sécurité type Kensington (anti-vol, pas anti-arrachement).
- L'étudiant s'assoit, branche le dongle, lance l'app. L'appairage dongle/session est automatique (le dongle annonce son ID, l'app l'associe à l'étudiant connecté).
- **Phase de calibration automatique** : l'app affiche un écran d'attente watermarké dynamique en plein écran. Le hub effectue 20 captures (chacune avec un pattern différent), calcule le ratio normalisé de référence. Si le ratio est sous le plancher → alerte au surveillant avant le début de l'examen. La master_key de session est transmise à l'app via le dongle à ce moment.
- **Cible : prêt à composer en moins de 3 minutes après l'installation.** Si le dry run dépasse 5 minutes, le protocole doit être revu.

**Après l'examen :**

- L'étudiant débranche le dongle et le laisse sur la table.
- Le surveillant vérifie la présence des dongles par comptage (LED intégrée clignotante si non retourné à l'état veille).
- Les dongles restent en salle. Pas de distribution/récupération individuelle.

### Coûts logistiques à intégrer

- Câbles de sécurité (~2 €/unité).
- Remplacement casse/perte : 5 % du parc par an (à budgéter).
- Mallette de stockage/transport entre salles si l'institution utilise plusieurs amphis.
- Temps humain : 1 technicien par salle de 50 pour le setup initial (15 min) et le support pendant les 5 premières minutes.

---

## 7. Modèle économique

### Positionnement prix

Le concurrent réel est le papier + correction manuelle, pas les logiciels de proctoring. Le coût total Panopticon (hardware + SaaS + logistique) doit rester **inférieur aux économies réalisées** par la correction automatique et la suppression de la logistique papier.

### Structure

- **Hardware** : vendu au coût ou proche du coût (razor model). Le dongle n'est pas un centre de profit. Target : < 30 € par dongle assemblé (prix institution) pour proto, < 20 € en grande série (PCB custom). BOM actuel : ~65-75 € proto (RPi + C790 + ATECC), ~25-30 € PCB custom (v8).
- **SaaS** : abonnement annuel par étudiant inscrit ou par session d'examen. C'est le centre de profit.
- **Services** : installation initiale, formation surveillants, template AIPD. Facturable au démarrage.

### Calcul de valeur pour l'institution (à fournir dans le kit commercial)

| Poste | Coût papier (estimé) | Coût Panopticon |
|---|---|---|
| Impression sujets (200 étudiants × 4 sessions) | ~800 €/an | 0 € |
| Correction manuelle (heures enseignant) | Variable, souvent 20-40h/session | Correction automatique |
| Logistique copies (distribution, ramassage, archivage) | Temps humain significatif | Remplacé par logistique dongle (plus léger) |
| Matériel Panopticon (200 dongles à ~8-10 €, amortis sur 3 ans) | — | ~550-670 €/an |
| Hub par salle (Pi 5 ou NUC, amortis sur 3 ans) | — | ~30-50 €/an/salle |
| AP WiFi dédiés (2 par salle, amortis sur 3 ans) | — | ~60 €/an/salle |
| Abonnement SaaS | — | À définir |

**Le SaaS doit être tarifé pour que le total Panopticon < total papier dès la deuxième année.**

---

## 8. Risques et plan de mitigation (révisé v6)

| Risque | Impact | Probabilité | Mitigation | Statut |
|---|---|---|---|---|
| ~~Faille mode étendu non résolue (forçage EDID insuffisant)~~ | ~~Critique~~ | ~~Moyenne~~ | ~~Prototype EDID~~ | **CONFIRMÉ (mars 2026).** Le forçage EDID ne bloque pas le mode étendu sur Windows 11. Pivot vers watermark spread-spectrum. |
| ~~Vérification croisée par hashing perceptuel insuffisante~~ | ~~Critique~~ | ~~Moyenne~~ | ~~Prototype pHash~~ | **CONFIRMÉ puis RÉSOLU (mars 2026).** Le hashing perceptuel génère des faux positifs. Remplacé par watermark spread-spectrum (zéro faux positif mesuré, ratio signal/bruit 85x). |
| ~~Attaque screenshot (watermark statique affiché en plein écran)~~ | ~~Critique — zéro compétence requise~~ | ~~Élevée~~ | ~~Watermark dynamique~~ | **RÉSOLU (mars 2026).** Le watermark dynamique (HMAC-SHA256, 1 pattern/seconde) rend tout screenshot invalide après 1 seconde. Testé et validé. |
| Robustesse du watermark sur capture hardware réelle (dongle RPi + TC358743) | Moyen | Moyen (seuil 98% doit être recalibré) | Test Étape 1 : proto sur 50 flux en conditions réelles, ajuster seuil si variance > 5%. | **Archivé en v8** : le TC358743 sur CSI élimine le problème dual USB de la v6. Pipeline de capture plus prévisible que MS2109 (pas d'MJPEG hardware double-compression). |
| Incompatibilité DP Alt Mode trop élevée (v6) | Critique — blocage adoption | Moyen (adaptateu HDMI fallback) | Enquête terrain auprès de 50 étudiants ESSEC pour vérifier la distribution USB-C DP Alt Mode vs HDMI vs USB-A. | **Archivé en v8** : estimation 70% USB-C DP Alt Mode natif (Macbooks + Dell XPS + Lenovo + ASUS modernes) + 30% fallback HDMI ~8€. Coût logistique acceptable pour couvrir 100% du parc. |
| Congestion WiFi en salle | Moyen — dégradation du temps réel | Moyenne | AP professionnels. Budget réseau : ~48 Mbps pour 50 étudiants en Q95. WiFi 6 confortable. |
| Panne internet en cours d'examen | Faible — dashboard distant indisponible, analyse locale non impactée | Faible | Hub continue l'analyse en local. Alertes stockées et synchronisées au retour de la connectivité. |
| Panne du hub en cours d'examen | Élevé — perte d'analyse et de filtrage réseau | Faible | App passe en mode dégradé (stockage local + sync ultérieur). Examen non interrompu. Hub de secours en spare recommandé. |
| Reverse engineering de l'app | Moyen — contournement soft | Faible (effort élevé par étudiant) | Signature vérifiée par dongle. Mises à jour fréquentes. Master_key unique par examen, jamais dans l'app. |
| **Master_key extractible en mémoire app (v8 résidu)** | Élevé (si debugger utilisé, clé compromise) | Moyenne (obfuscation + anti-debug) | Obfuscation binaire Tauri, détection anti-debug, API Windows pour détecter debugger. | **v8** : résidu accepté — la clé doit être transmise à l'app pour le dérivation locale des patterns. Mitigations suffisantes pour lever la barre contre la majorité des attaquants. |
| **Extraction master_key de l'app en mémoire (v8 résidu)** | Moyen — nécessite un debugger + compétence | Faible à moyen (obfuscation + anti-debug) | Architecture v9 aurait éliminé ce résidu (clé ne quitte jamais le dongle) mais ajoutait trop de complexité. v8 accepte le résidu mitigé pour garder l'archi simple. |
| Rejet par les enseignants/administration | Critique — pas d'adoption | Moyenne | Dry run logistique avant déploiement. Investir dans l'onboarding. **Import Moodle XML / QTI dès la V0.** |
| Attaque physique sur le dongle (interposition, remplacement) | Moyen | Faible | Authentification crypto dongle-serveur. Boîtier scellé. Vérification visuelle par surveillant. |

---

## 9. Roadmap (révisée v6)

### Phase 0 — Validation technique (terminée et en cours)

**Terminé :**
- ✅ Test de forçage EDID sur Windows 11 (CRU + écran externe). Résultat : miroir par défaut OK, extension possible en 2 clics. Le forçage EDID seul est insuffisant.
- ✅ Extraction EDID de l'écran interne (Sharp SHP1577) via registre Windows.
- ✅ Confirmation que Windows distingue les écrans par port physique (UID), pas par EDID.
- ✅ **Prototype hashing perceptuel (pHash, dHash, aHash).** Résultat : trop de faux positifs. Abandonné.
- ✅ **Prototype watermark spread-spectrum statique.** Résultat : détection fiable après JPEG Q95 + resize 960×540. Amplitude 6, ratio signal/bruit 85x, zéro faux positif, seuil 100%, plancher calibration 0.075. Validé en capture logicielle live sur Windows 11.
- ✅ **Watermark dynamique (HMAC-SHA256, 1 pattern/seconde).** Résultat : l'attaque triviale "screenshot + plein écran" est neutralisée. Détection normalisée par image d'examen réelle : ratio parfait = 1.0000, variance 0.00%, seuil 100% restauré. Dérivation cryptographique HKDF+HMAC imprévisible sans master_key. Validé en test synthétique et en capture logicielle live sur Windows 11.
- ✅ **Dimensionnement hub.** Pi 5 : 50 étudiants à 1 img/s (~70-80% CPU avec watermark dynamique, optimisable par pré-calcul des scores parfaits). NUC : 200+ étudiants.
- ✅ **Dimensionnement réseau.** JPEG Q95 à 1 img/s = ~120 Ko/s/étudiant. 48 Mbps pour 50 étudiants en WiFi local. Confortable.
- ✅ **Revue et durcissement du prototype (v6).** Bug `CALIBRATION_FLOOR=0` corrigé à 0.075. Seuil d'alerte abaissé de 100% à 98%. Migration `RandomState` → `Generator+SeedSequence`. Cache de scores parfaits implémenté. Optimisation `apply_watermark`. Vecteur master_key en mémoire documenté. Signaux comportementaux pour mode étendu passif documentés.
- ✅ **Détection du mode étendu côté app (v7).** Fonction `detect_display_mode()` implémentée : Windows CCD API (`QueryDisplayConfig`) pour topologie autoritaire (CLONE/EXTEND/INTERNAL/EXTERNAL), `EnumDisplayMonitors` pour géométries, fallback sur nombre d'écrans logiques. Info remontée à chaque cycle dans `live_monitor` avec alerte spécifique. macOS : stub. Corrections mineures : import `scipy.ndimage` top-level, guard `ECRAN_EXTERNE`, epoch robustifié, commentaire sel HKDF.

**À faire immédiatement :**
- ⬜ Reproduire le test EDID sur macOS (Apple Silicon). Emprunter un MacBook et tester avec un outil équivalent à CRU (SwitchResX ou un EDID override via `ioreg`).
- ⬜ **Commander breakout ATECC608B + dev board CH552.** C'est le go/no-go crypto. Valider la communication I2C CH552→ATECC608B, le challenge-response ECDH, la signature de hash, et la génération de patterns.
- ⬜ **Tester le watermark sur des contenus d'examen variés** : images, graphiques, zones sombres, zones claires. La normalisation par image réelle devrait compenser, mais à confirmer (capture logicielle — pas de dépendance hardware).

### Étape 1 — Validation crypto (go/no-go ATECC608B + firmware CH552)

> Objectif : prouver que le pipeline crypto ATECC608B fonctionne de bout en bout avec le CH552, et que le firmware USB device est fonctionnel. Un seul proto suffit (breakout ATECC608B + dev board CH552 ou Arduino).

- ⬜ Commander breakout ATECC608B (Adafruit/SparkFun, ~8 €) + dev board CH552 (~3 €)
- ⬜ **Valider le pipeline crypto** : implémenter le challenge-response ECDH via l'ATECC608B (`cryptoauthlib` ou implémentation I2C directe). Vérifier la dérivation de pattern et la signature de hash (~50-70 ms/signature ECDSA sur ATECC608B).
- ⬜ **Valider la communication USB** : firmware CH552 en USB CDC-ACM (port série virtuel). L'app envoie un hash, le CH552 le transmet à l'ATECC608B via I2C, la signature revient. Mesurer le round-trip.
- ⬜ **Tester le watermark sur des contenus variés** : images, graphiques, zones sombres/claires (pipeline de capture logiciel, identique au proto existant).
- ⬜ Reproduire le test EDID sur macOS (Apple Silicon) — toujours pertinent pour la couche 1 (miroir par défaut).

### Étape 2 — PCB + prototype fonctionnel (dongle + app + hub)

> Objectif : 50 étudiants qui composent normalement avec le système complet. Le PCB est commandé dès cette étape (PCB 2 couches trivial, pas besoin de proto breadboard intermédiaire si l'étape 1 valide).

- ⬜ **PCB dongle v1** : CH552 + ATECC608B + USB-A mâle + LED status. PCB 2 couches, design KiCad, fabrication + assemblage JLCPCB. BOM ~4-5 €/unité, assemblé ~8-10 €/unité. Commander 50 unités.
- ⬜ **Firmware dongle** : CH552 firmware C (SDCC) — USB CDC-ACM device + I2C master vers ATECC608B. Trois fonctions : (1) auth ECDH, (2) génération pattern HMAC(privkey, session_secret||slot), (3) signature hash ECDSA.
- ⬜ **App Tauri** : intégration dongle USB (port série virtuel), réception patterns, capture screenshots + envoi hash au dongle, envoi frames signées au hub. Scan de processus, détection display mode, lockdown (existants). **Import Moodle XML / QTI pour l'adoption enseignante.**
- ⬜ **Hub** (Raspberry Pi 5 ou NUC) : vérification signature des frames (rejet si invalide), détection watermark par corrélation normalisée, cache de scores parfaits, dashboard surveillant. **Distribution du session_secret au dongle via canal chiffré.**
- ⬜ **Calibration au handshake** : 20 captures, ratio normalisé de référence, plancher 0.075, seuil 98%.
- ⬜ **Test critique : watermark en conditions réelles.** 50 étudiants, interactions normales. Mesurer faux positifs. Tester fenêtres 5-50%.
- ⬜ **Test de charge hub** : 50 flux simultanés à 1 img/s.
- ⬜ **Dry run logistique** avec 50 étudiants volontaires. Cible : prêt à composer en <3 minutes.

### Étape 3 — Pilote institutionnel

> Objectif : passage à l'échelle. Le PCB est déjà celui de l'étape 2 (pas de miniaturisation nécessaire — le dongle est déjà une clé USB).

- ⬜ **Production** : commander 200+ dongles assemblés JLCPCB. Injection des clés ATECC608B en batch (provisioning script).
- ⬜ **Cloud** : dashboard surveillant web, corrélation inter-salles, gestion des sessions, distribution des session_secrets.
- ⬜ **Signaux comportementaux** (si pertinent après retour pilote) : patterns de saisie, position souris, corrélation multi-signaux pour mode étendu passif.
- ⬜ Architecture réseau documentée : guide de déploiement avec AP recommandés + option VLAN.
- ⬜ Template AIPD finalisé.
- ⬜ **Pilote** avec 1-2 institutions partenaires sur un semestre complet.

### Étape 4 — Commercialisation (post-pilote)

- Retour d'expérience pilote intégré.
- Optimisation coût BOM pour production volume (>1000 unités → BOM <3 €/unité).
- Kit commercial : calculateur ROI, template AIPD, guide de déploiement, programme de formation surveillants.

---

## 10. Questions ouvertes (révisées v6)

1. ~~**Forçage EDID**~~ → **Résolu.** Le forçage EDID ne bloque pas le mode étendu sur Windows 11. Architecture pivotée vers le watermark.
2. ~~**Robustesse de la vérification croisée visuelle (hashing perceptuel)**~~ → **Résolu.** Le hashing perceptuel génère des faux positifs. Remplacé par watermark spread-spectrum. Validé en capture logicielle : ratio signal/bruit 85x, zéro faux positif, seuil 100%.
3. ~~**Attaque screenshot avec watermark statique**~~ → **Résolu.** Le watermark dynamique (HMAC-SHA256, 1 pattern/seconde) rend tout screenshot invalide après 1 seconde. Score normalisé par image d'examen réelle : variance 0%, seuil 100%.
4. **Robustesse du watermark sur capture hardware réelle (TC358743)** → **GO/NO-GO critique.** Le dongle capture via TC358743 (HDMI→CSI). Pipeline différent du logiciel (Pillow). Seuil 98% doit être recalibré sur frames réelles. Livrables : données de recalibration du seuil sur 100+ capturesréelles, ajustement dynamique du seuil par hardware sig (résolution, compression JPEG SoC).
5. **Latence de la chaîne locale** : ~~Budget cible < 2 secondes.~~ → **Résolu en théorie.** 1 capture/seconde + détection en ~100-150 ms (watermark dynamique, 3 slots testés) = latence ~1 seconde. À confirmer sous charge réelle (50 flux simultanés). Optimisation possible : pré-calcul des scores parfaits par slot.
6. **Cadre juridique de la capture d'écran** : même sans stockage, la capture du signal GPU d'un appareil personnel en continu soulève des questions au-delà du RGPD (vie privée, proportionnalité). L'AIPD doit traiter ce point explicitement, et un avis juridique dédié est recommandé.
7. **Durabilité physique** : les connecteurs USB-C supportent ~10 000 cycles d'insertion. Avec 4 sessions/an × 3 ans × branchement/débranchement, c'est confortable — mais la casse accidentelle (câble tiré, chute) est le vrai risque. Quel taux de remplacement annuel budgéter ?
8. **⚠️ Adoption enseignante / intégration LMS (risque sous-estimé)** : le système ne vaut que si les enseignants créent leurs examens dans le format Panopticon. Quelle intégration avec les LMS existants (Moodle, etc.) ? Si l'enseignant doit ressaisir son QCM dans un outil propriétaire, l'adoption sera freinée. **Un import Moodle XML / QTI dès la V0 de l'app serait un accélérateur d'adoption majeur.** C'est potentiellement le risque le plus critique du projet — le système technique peut être parfait, si personne ne crée de contenu dedans, il ne sert à rien.
9. **Sécurité physique du hub** : le hub contient les captures en mémoire pendant l'examen et exécute la logique de détection. Un accès physique au hub pourrait compromettre l'analyse (extraction de la master_key). Le hub doit être dans un endroit non accessible aux étudiants.
10. **Comportement macOS** : les tests (EDID et watermark) n'ont été réalisés que sur Windows 11. macOS (Apple Silicon) gère les écrans différemment via CoreDisplay/SkyLight. Le miroir par défaut et le watermark doivent être validés séparément sur Mac.
11. **Indépendance du watermark au contenu** : le spread-spectrum est théoriquement indépendant du contenu affiché, mais des zones très sombres ou très claires (saturation à 0 ou 255) pourraient réduire l'amplitude effective du watermark. À tester avec des contenus d'examen variés (images, graphiques, formules). Note : la normalisation par image d'examen réelle compense partiellement ce problème (le score parfait intègre le même contenu).
12. **Synchronisation temporelle app/hub** : le watermark dynamique exige que l'app et le hub soient synchronisés sur le même slot temporel. La tolérance ±1 slot (fenêtre de 3 secondes) absorbe la dérive d'horloge et la latence WiFi. En production, l'epoch de session est distribuée par le hub au handshake. À valider sous charge (50 connexions simultanées).
13. **Master_key en mémoire app (v8 résidu)** → **Accepté en v8.** La clé est transmise à l'app pour simplifier l'architecture (pas de dépendance temps réel strict avec le dongle). Mitigations : obfuscation binaire, anti-debug, zero-ing mémoire. Le risque est maîtrisé — la majorité des étudiants ne peuvent pas extraire une clé en mémoire sans compétence en reverse engineering.
14. **Compatibilité DP Alt Mode vs HDMI fallback (v8)** → **Stratégie d'adoption.** Estimation 70% USB-C DP Alt Mode natif (no adapter), 30% HDMI fallback (~8€ adapter). Enquête terrain Étape 1 pour valider la distribution du parc ESSEC. Plan B : si ratio USB-C < 60%, augmenter la budget adapter ou pousser pour adoption BYOD strict USB-C.
15. **Seuil 98% à calibrer sur hardware réel (v8)** → **GO/NO-GO Étape 1.** Le TC358743 génère un pipeline de compression différent de Pillow (pas d'MJPEG hardware en double). Recalibration nécessaire : tester 100+ frames réelles, mesurer variance, ajuster seuil si > 5%. Livrable : courbe de réglage seuil vs résolution / qualité JPEG SoC.
16. **Firmware du SoC ARM (v8)** : le proto utilise Linux sur RPi Zero 2W. Le firmware custom doit : (1) initialiser V4L2 pour le TC358743, (2) compresser chaque frame en JPEG via turbojpeg, (3) signer le SHA256 via l'ATECC608B, (4) implémenter l'USB gadget CDC-ACM pour communiquer avec l'app (Tauri). Bibliothèques disponibles : `cryptoauthlib` (Microchip), `libjpeg-turbo`, `libcomposite` (Linux gadget). Risque : faible (tous les composants sont éprouvés, exemple : Raspberry Pi OS). Complexité estimée : 500-1000 lignes C.
17. **Provisioning des clés ATECC608B en batch (v8)** : chaque dongle doit recevoir une clé privée unique en usine lors du provisioning. Microchip propose un service de "secure provisioning" mais il faut évaluer le coût et la complexité pour des petites séries (50-200 unités). Alternative proto : provisioning manuel via un script Python + une breakout board ATECC608B + un RPi de prog avec `cryptoauthlib`. En PCB, le provisioning peut être délégué à JLCPCB (services spécialisés disponibles) ou effectué en-house avec un fixtures de programmation.

---

## 11. Comment reprendre le développement

### État du code

Le prototype actuel est un script Python unique (`panopticon_v6.py`) qui simule la chaîne complète :
- Génération d'une image de référence (fausse page d'examen)
- Dérivation cryptographique de la master_key (HKDF-SHA256 depuis server_secret + session_id)
- Application du watermark spread-spectrum **dynamique** (amplitude 6, pattern HMAC-SHA256 par slot de 1 seconde)
- Simulation de la compression dongle (resize 960×540 + JPEG Q95)
- Détection **normalisée** par corrélation (filtre passe-haut + moyenne brute résidu × pattern, divisé par le score parfait — **mis en cache** via `PerfectScoreCache` pour éviter le recalcul)
- **Détection du mode d'affichage** (miroir/étendu/single) via Windows CCD API, remontée à chaque cycle
- Calibration au démarrage (20 captures, ratio min = référence, **plancher 0.075 appliqué**)
- Surveillance continue à 1 image/seconde avec seuil à **98%** du ratio normalisé
- Affichage dynamique plein écran sur l'écran externe (mode `display`)

**Dépendances Python :** `Pillow`, `mss`, `numpy`, `scipy` (installées via `pip install Pillow mss numpy scipy`). `ctypes` (stdlib) est utilisé pour l'API Windows de détection du mode d'affichage.

**Note NumPy :** le script utilise `np.random.Generator` + `SeedSequence` (API moderne). La version minimum requise est NumPy ≥ 1.17. Toute version récente (2020+) convient.

**Commandes :**
```
python panopticon_v6.py test      → test synthétique complet (en mémoire, inclut attaque screenshot + info écran)
python panopticon_v6.py visual    → génère les images watermarkées pour inspection visuelle
python panopticon_v6.py display   → affiche le watermark dynamique en plein écran sur l'écran externe
python panopticon_v6.py live      → surveillance continue de l'écran externe (watermark + détection mode étendu)
```

**Test live (deux terminaux) :**
```
# Terminal 1 — affiche l'examen watermarké dynamique sur l'écran externe
python panopticon_v6.py display

# Terminal 2 — capture et vérifie (se synchronise automatiquement via fichier epoch)
python panopticon_v6.py live
```

**Configuration :** l'écran externe est codé en dur comme `ECRAN_EXTERNE = 2`. Vérifier avec `python -c "import mss; s = mss.mss(); [print(f'Ecran {i}: {m}') for i, m in enumerate(s.monitors)]"`.

### Prochaines actions concrètes

1. **Commander un Orange Pi Zero 2W + MS2109 + câble OTG** (~30 €). Brancher en HDMI sur le laptop, capturer avec le MS2109, vérifier que le ratio de corrélation normalisé reste ≥ 0.98 après la compression hardware. **Mesurer la variance du ratio sur 1000+ captures** pour fixer le seuil définitif (actuellement 98%, à ajuster). **Tester aussi le watermark dynamique** — vérifier que la rotation chaque seconde ne pose pas de problème de synchronisation avec la capture hardware.
2. **Tester sur macOS** (emprunter un MacBook). Le watermark est agnostique à l'OS mais le pipeline de capture peut différer.
3. **Tester avec des contenus d'examen variés** : images intégrées, graphiques, zones sombres/claires. La normalisation par image réelle devrait compenser les variations de contenu.
4. **Enquête terrain compatibilité DP Alt Mode** : contacter 2-3 institutions cibles, inventorier le parc laptop étudiant. Objectif : un chiffre de compatibilité réel, pas une estimation.
5. Si les tests hardware passent → passer au prototype Tauri (app V0) avec watermark dynamique intégré au rendu. **Prévoir un import Moodle XML / QTI dès la V0** pour l'adoption enseignante.

### Décisions prises et pourquoi

| Décision | Pourquoi |
|---|---|
| Watermark spread-spectrum, pas hashing perceptuel | Le hashing génère des faux positifs à chaque interaction de l'étudiant. Le watermark est indépendant du contenu. |
| **Watermark dynamique (1 pattern/seconde), pas statique** | **Un watermark statique est vulnérable à l'attaque triviale "screenshot + plein écran" — zéro compétence requise. Le watermark dynamique invalide tout screenshot après 1 seconde.** |
| **Dérivation HMAC-SHA256, pas hash simple** | **Un hash SHA256 de la clé + slot serait prévisible si la clé fuite. HKDF+HMAC est le standard crypto pour la dérivation de clés — résistant même si l'attaquant connaît l'algorithme, seule la master_key manque.** |
| **Normalisation par image d'examen réelle** | **Chaque pattern dynamique interagit différemment avec le contenu, créant ~1-2% de variance inter-slots. En normalisant par le score parfait (même pattern × même examen × même pipeline), le ratio est exactement 1.0 pour tous les slots. Seuil 98% confortable.** |
| **Détection multi-canal (R, G, B séparés)** | **Le watermark est appliqué sur les 3 canaux. Détecter sur R, G, B indépendamment et moyenner triple le nombre effectif de pixels, réduisant la variance.** |
| Amplitude 6 | Sweet spot : quasi-invisible (±6/255), ratio signal/bruit 85x en Q95. Marge confortable pour le plancher de calibration. |
| JPEG Q95, pas Q60 | Le flux reste en local (WiFi salle → hub). Q95 préserve mieux le watermark pour un surcoût réseau acceptable (48 Mbps pour 50 étudiants vs 2 Mbps en Q60). |
| 1 image/seconde | Détection en ~1s. Pi 5 tient 50 étudiants (avec watermark dynamique). Suffisant — un étudiant ne peut rien faire d'utile en 1 seconde. |
| Seuil 98% (normalisé) | En capture logicielle le ratio est 1.0, mais la capture hardware (MS2109) aura une compression JPEG différente de Pillow, un jitter temporel, et du bruit capteur. 98% absorbe cette variance sans sacrifier la sensibilité (~2% de l'écran couvert = détection). Ajustable après validation hardware. |
| Seuil 100% | ~~Le ratio normalisé est exactement 1.0 en fonctionnement normal. Toute baisse = alerte.~~ → **Remplacé par 98%.** Le 100% est valide en synthétique mais fragile en conditions réelles. |
| Calibration au handshake avec plancher | Empêche une calibration biaisée (fenêtre déjà ouverte). Le plancher rejette un ratio dégradé. 20 captures (au lieu de 10) pour mieux estimer le min avec des patterns dynamiques. |
| Détection par moyenne brute, pas corrélation normalisée | La corrélation normalisée crée un effet pervers : une zone uniforme (fenêtre noire) réduit le dénominateur et fait monter le score au lieu de le baisser. La moyenne brute est proportionnelle à la surface watermarkée visible. |
| Tolérance ±1 slot (fenêtre 3s) | Absorbe la dérive d'horloge et la latence WiFi. L'epoch de session est synchronisée au handshake. 1 seconde de screenshot dans la tolérance est inexploitable. |
| **np.random.Generator + SeedSequence** (v6) | **RandomState (legacy MT19937) ne garantit pas la stabilité du mapping seed→pattern entre versions de NumPy. Un changement silencieux casserait toutes les sessions en cours. SeedSequence offre un contrat de stabilité explicite.** |
| **Cache de pré-calcul des scores parfaits** (v6) | **Chaque capture déclenche 3 appels à compute_perfect_score (tolérance ±1). Le cache LRU évite le recalcul — le hub pré-calcule les slots à venir en arrière-plan. Divise la charge temps réel du hub par ~3.** |
| **Plancher de calibration 0.075** (v6, corrigé) | **Le code avait CALIBRATION_FLOOR=0 — le plancher n'était jamais appliqué (bug). Corrigé à 0.075 : rejette une calibration biaisée (étudiant qui calibre avec une fenêtre déjà ouverte).** |
