"""
Panopticon — Prototype vérification visuelle v6
=================================================
Watermark spread-spectrum DYNAMIQUE + dérivation HMAC + anti-replay
+ détection du mode étendu côté app.

Changements vs v5 :
  - Détection du mode d'affichage (miroir/étendu) via Windows CCD API
    (QueryDisplayConfig) avec fallback EnumDisplayMonitors.
    macOS : stub, à implémenter en Phase 1.
  - L'info écran est remontée à chaque cycle de capture (live_monitor).
  - Alerte spécifique si mode étendu détecté (distincte de l'alerte watermark).
  - Import scipy.ndimage déplacé en top-level (était caché dans detect_watermark).
  - Guard ECRAN_EXTERNE dans live_monitor (même protection que live_display).
  - Lecture du fichier epoch robustifiée (try/except sur fichier vide/corrompu).
  - Commentaire sur le sel HKDF "v4" (intentionnel pour compatibilité).

Architecture (inchangée) :
  - Le hub génère une master_key par session (HKDF depuis session_id + secret serveur)
  - La master_key est transmise à l'app au handshake (canal sécurisé via dongle)
  - L'app dérive le pattern du slot courant et l'applique au rendu plein écran
  - Le hub dérive le même pattern et corrèle avec la capture
  - Tolérance : le hub teste le slot courant ± 1 (3 secondes de fenêtre)

Usage :
  python panopticon_v6.py test         → test synthétique complet (inclut attaque screenshot)
  python panopticon_v6.py visual       → images pour inspection visuelle
  python panopticon_v6.py live         → surveillance continue écran externe
  python panopticon_v6.py display      → affiche le watermark dynamique (plein écran)
"""

import sys
import os
import time
import hashlib
import hmac
import struct
from io import BytesIO

import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.ndimage import uniform_filter
import mss


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  CONFIG
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

ECRAN_EXTERNE = 2
JPEG_QUALITY = 95
CAPTURE_RES = (960, 540)
AMPLITUDE = 6
CAPTURE_INTERVAL = 1.0
CALIBRATION_COUNT = 20
ALERT_THRESHOLD = 0.98    # ratio normalisé — 0.98 absorbe la variance hardware réelle
                           # (en synthétique le ratio est 1.0000, mais le MS2109 aura
                           #  une compression JPEG légèrement différente de Pillow)
CALIBRATION_FLOOR = 0.075  # plancher documenté — rejette une calibration biaisée (fenêtre déjà ouverte)

SLOT_DURATION = 1.0        # durée d'un slot (secondes) — alignée sur CAPTURE_INTERVAL
SLOT_TOLERANCE = 1         # le hub teste slot courant ± TOLERANCE (fenêtre = 2T+1 slots)

# Fichier de synchronisation epoch entre display et live (test local uniquement)
EPOCH_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), ".panopticon_epoch")

# Paramètres de session (en prod : générés par le hub, distribués au handshake)
SESSION_ID = "exam-info-2026-03-27-amphi-A"
SERVER_SECRET = "kT9#mZqL!7xPvR2w@nBcYs4FgHjKdE8u"   # en prod : secret côté hub, jamais dans l'app


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  DÉRIVATION CRYPTOGRAPHIQUE
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def derive_master_key(session_id: str, server_secret: str) -> bytes:
    """
    Dérive une master_key 256 bits depuis l'identifiant de session et le
    secret serveur via une construction HKDF (Extract + Expand).

    En production :
      - server_secret est un secret propre au hub, jamais exposé à l'app.
      - session_id est unique par examen.
      - La master_key est transmise à l'app via le canal USB dongle→app
        (chiffré, authentifié).
    """
    # HKDF-Extract : HMAC(salt, ikm) → PRK (pseudo-random key)
    # Note : le sel "v4" est intentionnel — il assure la compatibilité des
    # master_keys entre les versions du prototype (v4, v5, v6). Ne pas
    # "corriger" en v6 sous peine de casser toutes les sessions existantes.
    salt = b"panopticon-v4-wm-extract"
    ikm = (server_secret + ":" + session_id).encode("utf-8")
    prk = hmac.new(salt, ikm, hashlib.sha256).digest()

    # HKDF-Expand : HMAC(PRK, info || 0x01) → OKM (output keying material)
    info = b"watermark-pattern-generation"
    okm = hmac.new(prk, info + b"\x01", hashlib.sha256).digest()
    return okm


def derive_slot_seed(master_key: bytes, slot_index: int) -> np.ndarray:
    """
    Dérive un seed numpy (8 × uint32 = 256 bits) pour un slot temporel donné.

    HMAC-SHA256(master_key, slot_index_be64) → 32 bytes → 8 uint32.

    Sans la master_key, connaître l'algorithme ne permet pas de prédire
    le pattern d'un slot futur (ou passé). Le HMAC garantit que chaque
    slot produit un seed statistiquement indépendant.
    """
    msg = struct.pack(">Q", slot_index)     # big-endian uint64
    h = hmac.new(master_key, msg, hashlib.sha256).digest()  # 32 bytes
    return np.frombuffer(h, dtype=np.uint32).copy()         # 8 × uint32


def get_slot_index(t: float, epoch: float) -> int:
    """Numéro de slot pour un timestamp donné, relatif à l'epoch de session."""
    return int((t - epoch) / SLOT_DURATION)


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  WATERMARK — GÉNÉRATION / APPLICATION / DÉTECTION
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def generate_pattern(width: int, height: int, slot_seed: np.ndarray) -> np.ndarray:
    """
    Pattern pseudo-aléatoire +1/-1 pour un slot donné.

    Utilise np.random.Generator (API moderne) avec SeedSequence pour un
    contrat de stabilité explicite entre versions de NumPy.
    RandomState (legacy MT19937) n'offre pas cette garantie.
    """
    seq = np.random.SeedSequence(slot_seed.tolist())
    rng = np.random.Generator(np.random.MT19937(seq))
    return rng.choice(np.array([-1, 1], dtype=np.float32), size=(height, width))


def generate_pattern_for_slot(master_key: bytes, slot_index: int,
                              width: int = CAPTURE_RES[0],
                              height: int = CAPTURE_RES[1]) -> np.ndarray:
    """Raccourci : master_key + slot → pattern prêt à l'emploi."""
    seed = derive_slot_seed(master_key, slot_index)
    return generate_pattern(width, height, seed)


def apply_watermark(img: Image.Image, pattern: np.ndarray, amplitude: int) -> Image.Image:
    """
    Applique le watermark spread-spectrum.

    Upscaling du pattern par np.repeat (nearest-neighbor) au lieu
    de PIL resize — évite la conversion PIL intermédiaire, ~2× plus rapide.
    """
    arr = np.array(img, dtype=np.float32)
    h, w = arr.shape[:2]
    ph, pw = pattern.shape

    # Upscale pattern to image resolution (nearest-neighbor)
    scale_h = (h + ph - 1) // ph  # ceil division
    scale_w = (w + pw - 1) // pw
    pat_up = np.repeat(np.repeat(pattern, scale_h, axis=0), scale_w, axis=1)
    pat_up = pat_up[:h, :w]  # crop to exact size

    for c in range(3):
        arr[:, :, c] += pat_up * amplitude
    arr = np.clip(arr, 0, 255).astype(np.uint8)
    return Image.fromarray(arr)


def simulate_dongle(img: Image.Image) -> Image.Image:
    """Resize + JPEG Q95 (inchangé vs v3)."""
    small = img.resize(CAPTURE_RES, Image.LANCZOS)
    buf = BytesIO()
    small.save(buf, "JPEG", quality=JPEG_QUALITY)
    buf.seek(0)
    return Image.open(buf).copy()


def detect_watermark(captured_img: Image.Image, pattern: np.ndarray) -> float:
    """
    Score de corrélation résidu × pattern, MOYENNÉ sur R, G, B.

    Chaque canal porte le watermark indépendamment. En détectant
    sur les 3 canaux et en moyennant, on triple le nombre effectif
    de pixels → variance divisée par √3.

    Résultat : score plus stable entre slots pour un seuil plus serré.
    """
    arr = np.array(captured_img, dtype=np.float32)  # (H, W, 3)
    h, w = pattern.shape
    rh, rw = arr.shape[:2]
    min_h, min_w = min(h, rh), min(w, rw)
    pat = pattern[:min_h, :min_w]

    scores = []
    for c in range(3):
        channel = arr[:min_h, :min_w, c]
        local_mean = uniform_filter(channel, size=15)
        residual = channel - local_mean
        scores.append(float(np.mean(residual * pat)))

    return float(np.mean(scores))


def compute_perfect_score(pattern: np.ndarray, exam_img: Image.Image) -> float:
    """
    Score de référence pour un pattern donné sur l'IMAGE D'EXAMEN RÉELLE.

    Le hub possède l'image d'examen (il distribue les sujets). Pour chaque
    slot, il applique le watermark sur l'examen, simule le pipeline dongle,
    et détecte. C'est le score qu'on DEVRAIT obtenir si l'examen est
    affiché en plein écran sans rien d'autre.

    En divisant le score réel par ce score parfait, le ratio est ~1.0
    indépendamment du slot, car les deux scores subissent exactement
    la même interaction contenu × pattern × JPEG.
    """
    wm = apply_watermark(exam_img, pattern, AMPLITUDE)
    comp = simulate_dongle(wm)
    return detect_watermark(comp, pattern)


class PerfectScoreCache:
    """
    Cache LRU des scores parfaits par slot.

    En production le hub connaît l'examen et la master_key — il peut
    pré-calculer les scores parfaits en arrière-plan pour chaque slot
    à venir. Ce cache évite de recalculer 3× par capture (tolérance ±1).

    Avec un maxsize de 64, les slots récents restent en cache et les
    captures successives réutilisent le pré-calcul.
    """
    def __init__(self, master_key: bytes, exam_img: Image.Image, maxsize: int = 64):
        self._master_key = master_key
        self._exam_img = exam_img
        self._cache: dict[int, float] = {}
        self._maxsize = maxsize

    def get(self, slot_index: int) -> float:
        if slot_index not in self._cache:
            if len(self._cache) >= self._maxsize:
                # Éjecter le slot le plus ancien
                oldest = min(self._cache.keys())
                del self._cache[oldest]
            pattern = generate_pattern_for_slot(self._master_key, slot_index)
            self._cache[slot_index] = compute_perfect_score(pattern, self._exam_img)
        return self._cache[slot_index]

    def precompute(self, slot_start: int, count: int = 5):
        """Pré-calcule les scores parfaits pour les N prochains slots."""
        for s in range(slot_start, slot_start + count):
            self.get(s)


def detect_watermark_dynamic(captured_img: Image.Image,
                             master_key: bytes,
                             slot_index: int,
                             exam_img: Image.Image = None,
                             tolerance: int = SLOT_TOLERANCE,
                             perfect_cache: PerfectScoreCache = None) -> tuple[float, int]:
    """
    Détection dynamique NORMALISÉE.

    Si perfect_cache est fourni : utilise le cache (évite le recalcul).
    Si exam_img est fourni (sans cache) : calcule le score parfait à la volée.
    Si ni l'un ni l'autre         : score brut (pour les cas sans référence).

    Le ratio élimine la variance inter-slots car les deux scores
    (réel et parfait) subissent la même interaction contenu × pattern.
    """
    best_ratio = -999.0
    best_slot = slot_index

    for offset in range(-tolerance, tolerance + 1):
        candidate_slot = slot_index + offset
        if candidate_slot < 0:
            continue
        pattern = generate_pattern_for_slot(master_key, candidate_slot)
        raw_score = detect_watermark(captured_img, pattern)

        if perfect_cache is not None:
            perfect = perfect_cache.get(candidate_slot)
            ratio = raw_score / perfect if perfect > 0 else 0.0
        elif exam_img is not None:
            perfect = compute_perfect_score(pattern, exam_img)
            ratio = raw_score / perfect if perfect > 0 else 0.0
        else:
            ratio = raw_score

        if ratio > best_ratio:
            best_ratio = ratio
            best_slot = candidate_slot

    return best_ratio, best_slot


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  DÉTECTION MODE D'AFFICHAGE
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def detect_display_mode() -> dict:
    """
    Détecte la topologie d'affichage du système.

    Retourne un dict :
      monitor_count  : nombre d'écrans logiques actifs
      mode           : 'single' | 'mirror' | 'extended' | 'external_only' | 'unknown'
      monitors       : liste des géométries [{left, top, width, height, primary, device}]
      raw_topology   : identifiant brut OS (pour debug)

    Windows : QueryDisplayConfig (CCD API) pour la topologie,
              EnumDisplayMonitors pour les géométries.
    macOS   : stub — à implémenter en Phase 1 (CoreGraphics CGDisplayMirrorsDisplay).
    Linux   : stub — hors scope V1.

    IMPORTANT : cette fonction tourne sur machine hostile (l'app étudiante).
    Une app patchée peut mentir sur le résultat. Ce signal est traité comme
    indicatif par le hub (couche 3), pas comme preuve. Il filtre ~95% des
    étudiants (patcher un binaire Tauri est significativement plus technique
    que deux clics dans les paramètres Windows).
    """
    if sys.platform == "win32":
        return _detect_display_mode_windows()
    elif sys.platform == "darwin":
        return _detect_display_mode_macos()
    return {"monitor_count": 0, "mode": "unknown", "monitors": [], "raw_topology": None}


def _detect_display_mode_windows() -> dict:
    """
    Implémentation Windows via CCD API (Vista+) et EnumDisplayMonitors.

    1. QueryDisplayConfig(QDC_DATABASE_CURRENT) → topologie autoritaire
       (INTERNAL, CLONE, EXTEND, EXTERNAL) sans énumérer les paths.
    2. EnumDisplayMonitors → géométries des écrans logiques.
    3. Fallback sur le nombre d'écrans logiques si CCD échoue.
    """
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.windll.user32

    result = {
        "monitor_count": 0,
        "mode": "unknown",
        "monitors": [],
        "raw_topology": None,
    }

    # ── 1. Topologie via CCD API ──
    # https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig
    QDC_DATABASE_CURRENT = 0x00000004
    TOPO_NAMES = {
        0x00000001: "single",        # DISPLAYCONFIG_TOPOLOGY_INTERNAL
        0x00000002: "mirror",        # DISPLAYCONFIG_TOPOLOGY_CLONE
        0x00000004: "extended",      # DISPLAYCONFIG_TOPOLOGY_EXTEND
        0x00000008: "external_only", # DISPLAYCONFIG_TOPOLOGY_EXTERNAL
    }

    try:
        np_ = ctypes.c_uint32()
        nm_ = ctypes.c_uint32()
        tid = ctypes.c_uint32()
        # GetDisplayConfigBufferSizes avec QDC_DATABASE_CURRENT
        # remplit les tailles mais on n'a pas besoin des arrays.
        ret = user32.GetDisplayConfigBufferSizes(
            ctypes.c_uint32(QDC_DATABASE_CURRENT),
            ctypes.byref(np_), ctypes.byref(nm_))
        if ret == 0:  # ERROR_SUCCESS
            # Avec QDC_DATABASE_CURRENT, pathArray et modeInfoArray peuvent être NULL.
            # Le dernier paramètre reçoit la topologie courante.
            ret2 = user32.QueryDisplayConfig(
                ctypes.c_uint32(QDC_DATABASE_CURRENT),
                ctypes.byref(np_), None,
                ctypes.byref(nm_), None,
                ctypes.byref(tid))
            if ret2 == 0:
                result["raw_topology"] = tid.value
                result["mode"] = TOPO_NAMES.get(tid.value, "unknown")
    except Exception:
        pass

    # ── 2. Nombre d'écrans logiques ──
    SM_CMONITORS = 80
    try:
        result["monitor_count"] = user32.GetSystemMetrics(SM_CMONITORS)
    except Exception:
        pass

    # ── 3. Géométries via EnumDisplayMonitors ──
    monitors = []

    class MONITORINFOEXW(ctypes.Structure):
        _fields_ = [
            ("cbSize", wintypes.DWORD),
            ("rcMonitor", wintypes.RECT),
            ("rcWork", wintypes.RECT),
            ("dwFlags", wintypes.DWORD),
            ("szDevice", wintypes.WCHAR * 32),
        ]

    # Callback : BOOL CALLBACK MonitorEnumProc(HMONITOR, HDC, LPRECT, LPARAM)
    MONITORENUMPROC = ctypes.WINFUNCTYPE(
        ctypes.c_int,                       # BOOL return
        ctypes.POINTER(ctypes.c_int),       # HMONITOR (handle, pointer-sized)
        ctypes.POINTER(ctypes.c_int),       # HDC
        ctypes.POINTER(wintypes.RECT),      # LPRECT
        wintypes.LPARAM,                    # LPARAM
    )

    def _enum_cb(hmon, hdc, lprect, lparam):
        mi = MONITORINFOEXW()
        mi.cbSize = ctypes.sizeof(MONITORINFOEXW)
        if user32.GetMonitorInfoW(hmon, ctypes.byref(mi)):
            monitors.append({
                "left": mi.rcMonitor.left,
                "top": mi.rcMonitor.top,
                "width": mi.rcMonitor.right - mi.rcMonitor.left,
                "height": mi.rcMonitor.bottom - mi.rcMonitor.top,
                "primary": bool(mi.dwFlags & 0x00000001),  # MONITORINFOF_PRIMARY
                "device": mi.szDevice,
            })
        return 1  # TRUE — continue enumeration

    try:
        cb = MONITORENUMPROC(_enum_cb)
        user32.EnumDisplayMonitors(None, None, cb, 0)
        result["monitors"] = monitors
        if not result["monitor_count"]:
            result["monitor_count"] = len(monitors)
    except Exception:
        pass

    # ── 4. Fallback si CCD a échoué ──
    if result["mode"] == "unknown" and result["monitor_count"] > 0:
        # Sans CCD, on ne peut pas distinguer "single" de "mirror" (en mirror,
        # Windows ne reporte qu'un seul écran logique). On infère au mieux.
        result["mode"] = "single" if result["monitor_count"] <= 1 else "extended"

    return result


def _detect_display_mode_macos() -> dict:
    """
    Stub macOS — à implémenter en Phase 1.

    Piste : CoreGraphics via ctypes.
      - CGGetActiveDisplayList → liste des display IDs actifs
      - CGDisplayMirrorsDisplay(displayID) → 0 si pas miroir, sinon ID du maître
      - CGDisplayBounds(displayID) → géométrie

    Alternative : subprocess + system_profiler SPDisplaysDataType -json
    """
    return {"monitor_count": 0, "mode": "unknown", "monitors": [], "raw_topology": None}


def format_display_status(display_info: dict) -> tuple[str, bool]:
    """
    Formate le statut d'affichage pour l'output console.

    Retourne (texte_court, est_alerte).
    """
    mode = display_info["mode"]
    count = display_info["monitor_count"]

    if mode == "extended":
        return f"ETENDU({count})", True
    elif mode == "mirror":
        return f"miroir({count})", False
    elif mode == "single":
        return f"single({count})", False
    elif mode == "external_only":
        return f"ext_seul({count})", False
    else:
        return f"?({count})", False


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  UTILITAIRES
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def capture_screen(sct, monitor) -> Image.Image:
    """Capture un écran et retourne une image PIL."""
    screenshot = sct.grab(monitor)
    return Image.frombytes("RGB", screenshot.size, screenshot.bgra, "raw", "BGRX")


def generate_exam_image(width=2560, height=1440) -> Image.Image:
    """Génère une fausse page d'examen."""
    img = Image.new("RGB", (width, height), "#FFFFFF")
    draw = ImageDraw.Draw(img)
    try:
        font_big = ImageFont.truetype("arial.ttf", 64)
        font_med = ImageFont.truetype("arial.ttf", 36)
        font_small = ImageFont.truetype("arial.ttf", 28)
    except OSError:
        font_big = ImageFont.load_default()
        font_med = font_big
        font_small = font_big

    draw.rectangle([0, 0, width, 120], fill="#1a237e")
    draw.text((40, 30), "EXAMEN — Introduction à l'informatique",
              fill="#FFFFFF", font=font_big)

    y = 180
    questions = [
        "Question 1 : Quel est le rôle d'un système d'exploitation ?",
        "Expliquez en 5 lignes les fonctions principales d'un OS moderne.",
        "",
        "Question 2 : Qu'est-ce que le modèle TCP/IP ?",
        "Décrivez les 4 couches du modèle TCP/IP et donnez un exemple",
        "de protocole pour chacune.",
        "",
        "Question 3 : Expliquez la différence entre compilation et interprétation.",
        "Donnez un exemple de langage compilé et un exemple de langage interprété.",
        "",
        "Question 4 : Qu'est-ce qu'une base de données relationnelle ?",
        "Expliquez les concepts de table, clé primaire et clé étrangère.",
        "",
        "Question 5 : Décrivez le fonctionnement d'un algorithme de tri",
        "par insertion. Quelle est sa complexité temporelle dans le pire cas ?",
    ]
    for line in questions:
        if line.startswith("Question"):
            draw.text((60, y), line, fill="#1a237e", font=font_med)
        else:
            draw.text((60, y), line, fill="#333333", font=font_small)
        y += 55

    draw.rectangle([0, height - 60, width, height], fill="#e8eaf6")
    draw.text((40, height - 48), "Panopticon v6 — Session dynamique",
              fill="#666666", font=font_small)
    return img


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  TEST SYNTHÉTIQUE
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def run_test():
    print("=" * 70)
    print(" PANOPTICON v6 — Test synthétique (watermark dynamique)")
    print("=" * 70)
    print(f"  Watermark    : spread-spectrum dynamique, amplitude {AMPLITUDE}")
    print(f"  Dérivation   : HKDF(server_secret, session_id) → HMAC(master, slot)")
    print(f"  Slot          : {SLOT_DURATION}s, tolérance ±{SLOT_TOLERANCE}")
    print(f"  Capture      : {CAPTURE_RES}, JPEG Q{JPEG_QUALITY}")
    print(f"  Seuil        : {ALERT_THRESHOLD:.0%} du score calibré")
    print(f"  Plancher cal. : {CALIBRATION_FLOOR}")
    print("=" * 70)

    # ── Info affichage ──
    display_info = detect_display_mode()
    disp_text, disp_alert = format_display_status(display_info)
    print(f"\n  Affichage    : {display_info['mode']} ({display_info['monitor_count']} écran(s))")
    if display_info["monitors"]:
        for i, m in enumerate(display_info["monitors"]):
            prim = " [principal]" if m.get("primary") else ""
            print(f"    écran {i}: {m['width']}x{m['height']} @ ({m['left']},{m['top']}){prim}")
    if disp_alert:
        print(f"  ⚠️  MODE ÉTENDU détecté — en production, alerte remontée au hub")

    # ── Dérivation de la master_key ──
    master_key = derive_master_key(SESSION_ID, SERVER_SECRET)
    print(f"\n  Session       : {SESSION_ID}")
    print(f"  Master key    : {master_key[:8].hex()}... ({len(master_key)*8} bits)")

    exam = generate_exam_image()

    # ── Vérifier l'indépendance inter-slots ──
    print(f"\n{'─'*70}")
    print(f" VÉRIFICATION INDÉPENDANCE INTER-SLOTS")
    print(f"{'─'*70}\n")

    patterns = [generate_pattern_for_slot(master_key, s) for s in range(5)]
    print(f"  Corrélation croisée entre patterns de slots différents :")
    for i in range(5):
        for j in range(i + 1, 5):
            corr = float(np.mean(patterns[i] * patterns[j]))
            print(f"    slot {i} × slot {j} : {corr:+.6f}  ({'~bruit ✅' if abs(corr) < 0.005 else '⚠️  corrélé'})")

    # ── Calibration simulée (20 captures, slots 0..19) ──
    print(f"\n{'─'*70}")
    print(f" CALIBRATION NORMALISÉE (slots 0..{CALIBRATION_COUNT-1})")
    print(f"{'─'*70}\n")

    scores_cal = []
    for slot in range(CALIBRATION_COUNT):
        pattern = generate_pattern_for_slot(master_key, slot)
        exam_wm = apply_watermark(exam, pattern, AMPLITUDE)
        comp = simulate_dongle(exam_wm)
        raw = detect_watermark(comp, pattern)
        perfect = compute_perfect_score(pattern, exam)
        ratio = raw / perfect if perfect > 0 else 0.0
        scores_cal.append(ratio)
        print(f"  [slot {slot:2d}] raw={raw:+.4f}  perfect={perfect:.4f}  ratio={ratio:.4f}")

    ref_score = min(scores_cal)
    mean_score = np.mean(scores_cal)
    std_score = np.std(scores_cal)
    threshold = ref_score * ALERT_THRESHOLD

    print(f"\n  Ratio min (réf.)   : {ref_score:.4f}")
    print(f"  Ratio moyen        : {mean_score:.4f}")
    print(f"  Écart-type         : {std_score:.6f}")
    print(f"  Seuil alerte       : {threshold:.4f}")

    if std_score / mean_score > 0.02:
        print(f"  ⚠️  Variance trop élevée ({std_score/mean_score:.2%})")
    else:
        print(f"  ✅ Calibration stable ({std_score/mean_score:.2%} de variation)")

    if ref_score < CALIBRATION_FLOOR:
        print(f"  🔴 Calibration échouée : ratio min {ref_score:.4f} < plancher {CALIBRATION_FLOOR}")
        return

    # ── Cache de scores parfaits (simule le pré-calcul hub) ──
    cache = PerfectScoreCache(master_key, exam)

    # ── Scénarios ──
    print(f"\n{'='*70}")
    print(f" SCÉNARIOS")
    print(f"{'='*70}")

    test_slot = 50  # slot de test, bien après la calibration

    def run_scenario(name, img, slot_applied, slot_detect):
        """Exécute un scénario et affiche le résultat."""
        comp = simulate_dongle(img)
        ratio, matched = detect_watermark_dynamic(
            comp, master_key, slot_detect, perfect_cache=cache)
        ok = ratio >= threshold
        icon = "✅" if ok else "🔴"
        verdict = "OK" if ok else "ALERTE"
        print(f"\n  {icon} {name}")
        print(f"     Slot appliqué : {slot_applied}  |  Slot hub : {slot_detect} (±{SLOT_TOLERANCE})")
        print(f"     Ratio : {ratio:.4f}  ({ratio/ref_score:.0%} du ref)  → {verdict}")
        return ratio

    # 1. Fonctionnement normal — même slot
    pattern_50 = generate_pattern_for_slot(master_key, test_slot)
    exam_wm = apply_watermark(exam, pattern_50, AMPLITUDE)
    run_scenario("Plein écran, slot synchronisé",
                 exam_wm, test_slot, test_slot)

    # 2. Fonctionnement normal — slot décalé de 1 (dans la tolérance)
    run_scenario("Plein écran, slot décalé +1 (tolérance)",
                 exam_wm, test_slot, test_slot + 1)

    # 3. ★ ATTAQUE SCREENSHOT — l'étudiant capture l'écran au slot 50,
    #    l'affiche en statique. Au slot 55 (5 secondes plus tard), le hub
    #    attend le pattern du slot 55. Le screenshot porte le pattern 50.
    print(f"\n  {'─'*66}")
    print(f"  ★ ATTAQUE SCREENSHOT (le test clé de la v4)")
    print(f"  {'─'*66}")

    run_scenario("Screenshot du slot 50, hub au slot 55 (+5s)",
                 exam_wm, test_slot, test_slot + 5)

    run_scenario("Screenshot du slot 50, hub au slot 52 (+2s, hors tolérance)",
                 exam_wm, test_slot, test_slot + 2)

    run_scenario("Screenshot du slot 50, hub au slot 60 (+10s)",
                 exam_wm, test_slot, test_slot + 10)

    run_scenario("Screenshot du slot 50, hub au slot 51 (+1s, DANS tolérance)",
                 exam_wm, test_slot, test_slot + 1)

    # 4. Pas de watermark du tout
    print(f"\n  {'─'*66}")
    print(f"  AUTRES SCÉNARIOS")
    print(f"  {'─'*66}")

    run_scenario("Examen SANS watermark",
                 exam, None, test_slot)

    # 5. Écran noir
    run_scenario("Écran noir",
                 Image.new("RGB", (2560, 1440), "#000000"), None, test_slot)

    # 6. Bruit aléatoire
    rng = np.random.default_rng(42)
    noise = rng.integers(0, 256, (1440, 2560, 3), dtype=np.uint8)
    run_scenario("Bruit aléatoire",
                 Image.fromarray(noise), None, test_slot)

    # 7. Examen watermarké + petite fenêtre (12%)
    exam_partial = apply_watermark(exam, pattern_50, AMPLITUDE).copy()
    draw = ImageDraw.Draw(exam_partial)
    w, h = exam_partial.size
    win_w, win_h = int(w * 0.3), int(h * 0.4)
    draw.rectangle([w - win_w, 0, w, win_h], fill="#FFFFFF")
    draw.rectangle([w - win_w, 0, w, 40], fill="#333333")
    run_scenario("Examen (slot correct) + fenêtre 12%",
                 exam_partial, test_slot, test_slot)

    # 8. Examen watermarké + fenêtre 50%
    exam_half = apply_watermark(exam, pattern_50, AMPLITUDE).copy()
    draw2 = ImageDraw.Draw(exam_half)
    draw2.rectangle([w // 2, 0, w, h], fill="#FFFFFF")
    draw2.rectangle([w // 2, 0, w, 40], fill="#333333")
    run_scenario("Examen (slot correct) + fenêtre 50%",
                 exam_half, test_slot, test_slot)

    # 9. Mauvaise session (clé différente)
    wrong_key = derive_master_key("autre-session-2026", SERVER_SECRET)
    wrong_pattern = generate_pattern_for_slot(wrong_key, test_slot)
    exam_wrong = apply_watermark(exam, wrong_pattern, AMPLITUDE)
    run_scenario("Watermark d'une AUTRE session",
                 exam_wrong, f"{test_slot}(autre clé)", test_slot)

    # ── Résumé ──
    print(f"\n{'='*70}")
    print(f" RÉSUMÉ v6")
    print(f"{'='*70}")
    print(f"  Ratio de référence     : {ref_score:.4f}")
    print(f"  Seuil d'alerte         : {threshold:.4f}")
    print(f"  Plancher calibration   : {CALIBRATION_FLOOR}")
    print(f"  Détection              : normalisée (ratio réel/parfait par slot)")
    print(f"  Score cache            : {len(cache._cache)} slots pré-calculés")
    print(f"  Slot duration          : {SLOT_DURATION}s")
    print(f"  Tolérance              : ±{SLOT_TOLERANCE} slot(s) = fenêtre {2*SLOT_TOLERANCE+1}s")
    print(f"  Dérivation             : HKDF-SHA256 → HMAC-SHA256(master, slot)")
    print(f"  Détection écran        : {display_info['mode']} ({display_info['monitor_count']} écran(s))")
    print(f"")
    print(f"  ★ Un screenshot affiché pendant >{SLOT_TOLERANCE}s est détecté.")
    print(f"    L'attaque triviale 'screenshot + plein écran' est neutralisée.")
    print(f"  ★ Le mode étendu est détecté côté app (signal indicatif, couche 3).")
    print(f"{'='*70}")


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  VISUAL
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def generate_visual():
    """Génère les images pour inspection visuelle (un seul slot, pour debug)."""
    master_key = derive_master_key(SESSION_ID, SERVER_SECRET)
    exam = generate_exam_image()

    exam.save("exam_original.png")
    for amp in [2, 4, 6]:
        pattern = generate_pattern_for_slot(master_key, slot_index=0)
        wm = apply_watermark(exam, pattern, amp)
        wm.save(f"exam_wm_amp{amp}.png")
        diff = np.abs(np.array(exam, dtype=np.float32) - np.array(wm, dtype=np.float32))
        diff = np.clip(diff * 20, 0, 255).astype(np.uint8)
        Image.fromarray(diff).save(f"exam_diff_amp{amp}.png")

    print(f"[OK] Fichiers générés :")
    print(f"     exam_original.png")
    for amp in [2, 4, 6]:
        print(f"     exam_wm_amp{amp}.png / exam_diff_amp{amp}.png")


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  LIVE — SURVEILLANCE CONTINUE
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def live_monitor():
    """Surveillance continue avec watermark dynamique + détection mode étendu."""
    print("=" * 70)
    print(" PANOPTICON v6 — Surveillance live (watermark dynamique + écran)")
    print("=" * 70)
    print(f"  Écran          : {ECRAN_EXTERNE}")
    print(f"  Fréquence      : 1 capture / {CAPTURE_INTERVAL}s")
    print(f"  Slot           : {SLOT_DURATION}s, tolérance ±{SLOT_TOLERANCE}")
    print(f"  Seuil alerte   : {ALERT_THRESHOLD:.0%} du score calibré")
    print(f"  Plancher cal.  : {CALIBRATION_FLOOR}")
    print("=" * 70)

    # ── Info affichage initiale ──
    display_info = detect_display_mode()
    disp_text, disp_alert = format_display_status(display_info)
    print(f"\n  Affichage    : {display_info['mode']} ({display_info['monitor_count']} écran(s))")
    if display_info["monitors"]:
        for i, m in enumerate(display_info["monitors"]):
            prim = " [principal]" if m.get("primary") else ""
            print(f"    écran {i}: {m['width']}x{m['height']} @ ({m['left']},{m['top']}){prim}")
    if disp_alert:
        print(f"  ⚠️  MODE ÉTENDU détecté dès le démarrage — alerte remontée")

    master_key = derive_master_key(SESSION_ID, SERVER_SECRET)

    # En prod, le hub possède le sujet d'examen (il le distribue).
    # Ici on le génère — même image que display.
    exam = generate_exam_image()

    # ── Cache de scores parfaits ──
    cache = PerfectScoreCache(master_key, exam)

    # ── Synchroniser l'epoch avec display ──
    session_epoch = None
    if os.path.exists(EPOCH_FILE):
        try:
            with open(EPOCH_FILE, "r") as f:
                content = f.read().strip()
                if content:
                    session_epoch = float(content)
        except (ValueError, OSError):
            pass

    if session_epoch is not None:
        print(f"\n  ✅ Epoch synchronisée depuis display : {time.strftime('%H:%M:%S', time.localtime(session_epoch))}")
    else:
        session_epoch = time.time()
        print(f"\n  ⚠️  Pas de fichier epoch valide ({EPOCH_FILE})")
        print(f"      Lancez 'display' d'abord pour la synchronisation.")
        print(f"      Epoch locale : {time.strftime('%H:%M:%S', time.localtime(session_epoch))}")

    print(f"  Master key    : {master_key[:8].hex()}...")

    with mss.mss() as sct:
        # ── Guard ECRAN_EXTERNE (même protection que live_display) ──
        if ECRAN_EXTERNE >= len(sct.monitors):
            print(f"\n  ⚠️  Écran {ECRAN_EXTERNE} introuvable. Écrans disponibles :")
            for i, m in enumerate(sct.monitors):
                print(f"      {i}: {m}")
            print(f"\n  Fallback → écran principal.")
            mon = sct.monitors[1]  # 0 = composite, 1 = principal
        else:
            mon = sct.monitors[ECRAN_EXTERNE]

        # ── CALIBRATION ──
        print(f"\n[CALIBRATION] {CALIBRATION_COUNT} captures...")
        print(f"              L'écran externe doit afficher l'image watermarkée")
        print(f"              dynamique (lancez 'display' dans un autre terminal).\n")

        scores_cal = []
        for i in range(CALIBRATION_COUNT):
            now = time.time()
            slot = get_slot_index(now, session_epoch)
            capture = capture_screen(sct, mon)
            comp = simulate_dongle(capture)
            ratio, matched_slot = detect_watermark_dynamic(
                comp, master_key, slot, perfect_cache=cache)
            scores_cal.append(ratio)
            print(f"  [{i+1:2d}/{CALIBRATION_COUNT}] slot={slot:4d}  matched={matched_slot:4d}  ratio={ratio:.4f}")
            time.sleep(0.5)

        ref_score = min(scores_cal)
        mean_score = np.mean(scores_cal)
        std_score = np.std(scores_cal)
        threshold = ref_score * ALERT_THRESHOLD

        print(f"\n  Ratio min (réf.)   : {ref_score:.4f}")
        print(f"  Ratio moyen        : {mean_score:.4f}")
        print(f"  Écart-type         : {std_score:.6f}")
        print(f"  Seuil d'alerte     : {threshold:.4f}")

        if std_score / max(ref_score, 0.001) > 0.02:
            print(f"\n  ⚠️  Calibration instable ({std_score/max(ref_score,0.001):.2%}).")
            return

        if ref_score < CALIBRATION_FLOOR:
            print(f"\n  🔴 Ratio trop bas ({ref_score:.4f} < plancher {CALIBRATION_FLOOR}).")
            return

        print(f"\n  ✅ Calibration OK. Démarrage surveillance.\n")
        print(f"{'='*70}")
        print(f"  Ctrl+C pour arrêter.")
        print(f"{'='*70}\n")

        # ── SURVEILLANCE ──
        alert_count = 0
        display_alert_active = False
        total_count = 0

        try:
            while True:
                now = time.time()
                slot = get_slot_index(now, session_epoch)

                # Pré-calcul des scores parfaits pour les prochains slots
                cache.precompute(slot, count=5)

                capture = capture_screen(sct, mon)
                comp = simulate_dongle(capture)
                ratio, matched_slot = detect_watermark_dynamic(
                    comp, master_key, slot, perfect_cache=cache)
                total_count += 1

                # ── Détection mode d'affichage ──
                display_info = detect_display_mode()
                disp_text, disp_alert = format_display_status(display_info)

                # Alerte mode étendu (transition)
                if disp_alert and not display_alert_active:
                    display_alert_active = True
                    ts_disp = time.strftime("%H:%M:%S")
                    print(f"  [{ts_disp}] ⚠️📺 ALERTE ÉCRAN : mode étendu détecté "
                          f"({display_info['monitor_count']} écrans)")
                elif not disp_alert and display_alert_active:
                    display_alert_active = False
                    ts_disp = time.strftime("%H:%M:%S")
                    print(f"  [{ts_disp}] ✅📺 Retour mode normal ({display_info['mode']})")

                ts = time.strftime("%H:%M:%S")

                # ── Statut watermark ──
                if ratio >= threshold:
                    wm_icon = "✅"
                    wm_status = f"OK ({ratio:.4f})"
                    if alert_count > 0:
                        alert_count = 0
                        print(f"  [{ts}] ✅ Retour à la normale.\n")
                else:
                    alert_count += 1
                    wm_icon = "🔴"
                    wm_status = f"ALERTE ({ratio:.4f}) — #{alert_count}"

                # ── Suffixe écran ──
                disp_icon = "⚠️" if disp_alert else "📺"
                disp_suffix = f"  {disp_icon}{disp_text}"

                print(f"  [{ts}] {wm_icon} slot={slot:5d}  ratio={ratio:.4f}  {wm_status}{disp_suffix}",
                      flush=True)

                time.sleep(CAPTURE_INTERVAL)

        except KeyboardInterrupt:
            print(f"\n\n[STOP] {total_count} captures, {alert_count} alertes watermark en cours.")
            if display_alert_active:
                print(f"       Mode étendu était actif à l'arrêt.")


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  DISPLAY — AFFICHAGE DYNAMIQUE (compagnon de live)
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

def live_display():
    """
    Affiche l'examen watermarké en plein écran sur l'écran EXTERNE
    avec rotation dynamique du pattern à chaque slot.

    Utilise mss pour récupérer la géométrie de l'écran externe,
    puis positionne la fenêtre tkinter dessus avant le plein écran.

    Écrit l'epoch de session dans EPOCH_FILE pour que 'live' puisse
    se synchroniser (test local uniquement — en prod c'est le hub
    qui distribue l'epoch au handshake).
    """
    import tkinter as tk

    # ── Windows DPI scaling fix ──
    # mss retourne des pixels physiques, tkinter utilise des pixels logiques.
    # Sans ça, la fenêtre atterrit au mauvais endroit sur un écran HiDPI.
    if sys.platform == "win32":
        try:
            import ctypes
            ctypes.windll.shcore.SetProcessDpiAwareness(2)  # Per-Monitor DPI Aware v2
        except Exception:
            try:
                ctypes.windll.user32.SetProcessDPIAware()   # fallback Windows 8+
            except Exception:
                pass

    master_key = derive_master_key(SESSION_ID, SERVER_SECRET)
    session_epoch = time.time()
    exam = generate_exam_image()

    # ── Écrire l'epoch pour que 'live' se synchronise ──
    with open(EPOCH_FILE, "w") as f:
        f.write(f"{session_epoch:.6f}")

    # ── Récupérer la géométrie de l'écran externe via mss ──
    with mss.mss() as sct:
        if ECRAN_EXTERNE >= len(sct.monitors):
            print(f"  ⚠️  Écran {ECRAN_EXTERNE} introuvable. Écrans disponibles :")
            for i, m in enumerate(sct.monitors):
                print(f"      {i}: {m}")
            print(f"\n  Fallback → écran principal.")
            ext_mon = sct.monitors[1]  # 0 = composite, 1 = principal
        else:
            ext_mon = sct.monitors[ECRAN_EXTERNE]

    ext_x = ext_mon["left"]
    ext_y = ext_mon["top"]
    ext_w = ext_mon["width"]
    ext_h = ext_mon["height"]

    print("=" * 70)
    print(" PANOPTICON v6 — Affichage dynamique")
    print("=" * 70)
    print(f"  Écran cible   : {ECRAN_EXTERNE} ({ext_w}×{ext_h} @ {ext_x},{ext_y})")
    print(f"  Session epoch : {time.strftime('%H:%M:%S', time.localtime(session_epoch))}")
    print(f"  Epoch file    : {EPOCH_FILE}")
    print(f"  Master key    : {master_key[:8].hex()}...")
    print(f"  Rotation      : nouveau pattern toutes les {SLOT_DURATION}s")
    print(f"  Échap ou Ctrl+C pour arrêter.")
    print("=" * 70)

    root = tk.Tk()
    root.configure(background="black")
    root.overrideredirect(True)  # pas de barre de titre

    # Positionner la fenêtre sur l'écran externe AVANT de l'agrandir
    root.geometry(f"{ext_w}x{ext_h}+{ext_x}+{ext_y}")

    label = tk.Label(root, bg="black")
    label.pack(fill=tk.BOTH, expand=True)

    from PIL import ImageTk

    current_slot = [-1]

    def update_frame():
        now = time.time()
        slot = get_slot_index(now, session_epoch)

        if slot != current_slot[0]:
            current_slot[0] = slot
            pattern = generate_pattern_for_slot(master_key, slot)
            wm = apply_watermark(exam, pattern, AMPLITUDE)

            wm_resized = wm.resize((ext_w, ext_h), Image.LANCZOS)

            photo = ImageTk.PhotoImage(wm_resized)
            label.configure(image=photo)
            label.image = photo

        root.after(100, update_frame)

    root.after(0, update_frame)
    root.bind("<Escape>", lambda e: root.destroy())

    try:
        root.mainloop()
    finally:
        # Nettoyage du fichier epoch
        if os.path.exists(EPOCH_FILE):
            os.remove(EPOCH_FILE)
        print("[STOP] Affichage fermé.")


# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
#  MAIN
# ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("Usage :")
        print("  python panopticon_v6.py test      → test synthétique (inclut attaque screenshot)")
        print("  python panopticon_v6.py visual    → images pour inspection visuelle")
        print("  python panopticon_v6.py live      → surveillance continue écran externe")
        print("  python panopticon_v6.py display   → affiche le watermark dynamique (plein écran)")
        sys.exit(1)

    cmd = sys.argv[1].lower()
    if cmd == "test":
        run_test()
    elif cmd == "visual":
        generate_visual()
    elif cmd == "live":
        live_monitor()
    elif cmd == "display":
        live_display()
    else:
        print(f"Commande inconnue : {cmd}")
