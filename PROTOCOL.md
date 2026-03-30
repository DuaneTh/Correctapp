# Protocole de communication App ↔ Hub

> Version 1.0 — 30 mars 2026

## Vue d'ensemble

L'app Tauri (PC étudiant) communique avec le hub (serveur local en salle) via deux canaux :
- **HTTP REST** pour le handshake initial et les rapports périodiques
- **WebSocket** pour le flux continu de captures (simulation dongle)

Le hub tourne sur `localhost:3001` en développement. En production, il sera sur le réseau local de la salle d'examen (IP fixe du hub, distribuée par DHCP ou configuration).

## Séquence complète

```
App                                Hub
 |                                  |
 |  1. POST /sessions/join          |   Handshake : l'app rejoint une session
 |  { student_id }                  |   existante par son session_id
 |  -------------------------------->
 |                                  |
 |  { session_id, master_key_hex,   |   Le hub retourne la master_key,
 |    session_epoch, exam_url,      |   l'epoch et l'URL de l'examen
 |    hub_time }                    |
 |  <--------------------------------
 |                                  |
 |  2. WS /ws/capture/:session_id   |   Ouverture du canal capture
 |  ================================>
 |                                  |
 |  [Binary: JPEG 960x540 Q95]     |   Chaque seconde : envoi d'une frame
 |  -------------------------------->
 |                                  |
 |  { "raw_score": 0.085,           |   Le hub répond avec le résultat
 |    "ratio": 1.0, "detected":     |   de détection pour cette frame
 |    true, ... }                   |
 |  <--------------------------------
 |                                  |
 |  3. POST /sessions/:id/report    |   Toutes les 3s : signaux soft
 |  { display_mode, processes, ... } |
 |  -------------------------------->
 |                                  |
```

## 1. Handshake — POST /sessions/{id}/join

**Contexte** : le surveillant a déjà créé la session sur le hub (via le dashboard) avec l'image d'examen. L'app connaît l'ID de session (affiché au tableau, QR code, ou distribué par le hub via mDNS).

**Requête** :
```json
POST /sessions/{session_id}/join
Content-Type: application/json

{
  "student_id": "B00815051",
  "app_version": "0.1.0",
  "os": "windows",
  "machine_id": "hash-of-hardware-id"
}
```

**Réponse** (200 OK) :
```json
{
  "session_id": "uuid-de-la-session",
  "master_key_hex": "033720d710335d3c...",
  "session_epoch": 1743321600,
  "exam_url": "https://moodle.essec.edu/exam/123",
  "hub_time": 1743321605.123,
  "capture_interval_ms": 1000,
  "slot_duration_ms": 1000
}
```

**Champs clés** :
- `master_key_hex` : 64 caractères hex (32 bytes). Le hub la dérive à la création de session ; l'app n'a plus besoin du server_secret.
- `session_epoch` : timestamp UNIX (secondes) de début de session. `slot_index = floor((now - epoch) / slot_duration)`.
- `hub_time` : timestamp UNIX du hub au moment de la réponse. L'app calcule le delta `hub_time - local_time` pour synchroniser les slots.
- `exam_url` : URL de l'examen à charger dans l'iframe.

## 2. Flux de captures — WS /ws/capture/{session_id}

**Protocole WebSocket** : l'app envoie des messages binaires (JPEG brut), le hub répond en JSON.

**Frame envoyée par l'app** : message binaire, contenu = JPEG 960×540. La qualité JPEG dépend du mode de capture adaptatif (voir ci-dessous).

En mode simulation mono-PC (pas de dongle), l'app fait un screenshot de son propre écran via Win32 GDI (StretchBlt + GetDIBits 24-bit BGR), le resize à 960×540, swaps BGR→RGB, et encode en JPEG.

**Réponse du hub** (JSON text message) :
```json
{
  "raw_score": 0.0857,
  "perfect_score": 0.0857,
  "ratio": 1.0000,
  "threshold": 0.98,
  "detected": true,
  "slot_index": 42,
  "capture_mode": "normal"
}
```

### Capture adaptative (v1.1 — 30 mars 2026)

Le hub contrôle dynamiquement la qualité et le rythme des captures via le champ `capture_mode` :

| Mode     | JPEG Quality | Intervalle | Déclencheur                     |
|----------|:------------|:-----------|:--------------------------------|
| `normal` | Q80         | ~1s        | Watermark détecté (ratio ≥ seuil) ou calibration en cours |
| `alert`  | Q95         | ~0.5s      | Anomalie détectée (ratio < seuil) |

**Comportement :**
- En mode `alert`, le hub **stocke les JPEG bruts** comme preuves visuelles (max 200 frames/session). Le surveillant peut les consulter sur le dashboard pour comprendre ce qui s'est passé.
- L'app bascule automatiquement entre les modes en lisant `capture_mode` dans chaque réponse de détection.
- Le mode `normal` (Q80) économise ~60% de bande passante vs Q95. La détection reste fiable car le watermark (±6 sur 0-255) survit largement à la compression Q80.
- En mode `alert`, le Q95 préserve le maximum de détails visuels pour l'analyse du surveillant.

## 3. Rapports — POST /sessions/{id}/report

Envoyé toutes les 3 secondes. Signaux soft (non fiables, best effort).

```json
{
  "forbidden_processes": ["chatgpt.exe"],
  "display_mode": "extended",
  "monitor_count": 2,
  "vm_detected": false,
  "rdp_session": false
}
```

## 4. Synchronisation temporelle

Le slot_index est calculé comme : `floor((current_time - session_epoch))` (1 slot par seconde).

L'app et le hub doivent être synchronisés. Au handshake, l'app reçoit `hub_time` et calcule :
```
time_offset = hub_time - local_time
```
Ensuite, pour chaque frame, l'app calcule le slot comme :
```
corrected_time = local_time + time_offset
slot_index = floor(corrected_time - session_epoch)
```

Le hub teste slot ±1 (tolérance de 3 secondes) pour absorber la dérive résiduelle.

## 5. Mode simulation mono-PC

Sans dongle ni hub séparé, tout tourne sur le même PC :
- Hub = `cargo run` dans `hub/panopticon-hub/` → écoute sur `localhost:3001`
- App = `dev.bat` dans `test/panopticon-app/` → se connecte à `localhost:3001`
- Capture = screenshot logiciel de l'écran de l'app elle-même

**Limitation connue** : l'app capture son propre écran, donc le watermark est toujours présent dans la capture → le score sera toujours ~1.0. Pour tester la détection d'anomalies, on peut :
- Ouvrir une fenêtre par-dessus l'app (simule une triche)
- Envoyer une image JPEG statique au lieu d'un screenshot live (simule un screenshot figé)
- Modifier l'amplitude du watermark à 0 (simule une app patchée)

**Limite hard** : la capture logicielle ne teste PAS la compression hardware du MS2109. Le seuil de 98% est calibré pour la compression Pillow/image-rs, pas pour le codec du dongle. → **C'est le point où il faudra du hardware réel.**
