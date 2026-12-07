"""Strumenti comuni per l'AI integrata (fork): file JSONL, richieste a un server compatibile
con l'API OpenAI (LM Studio, llama-server) e controllo delle risposte.

Il controllo è la copia in Python di `src-tauri/src/coach/check.rs`: stesse regole, da tenere
allineate. Solo libreria standard (funziona con il Python 3.9 di macOS).
"""

import json
import re
import time
import urllib.error
import urllib.request

# --- File -------------------------------------------------------------------------------


def load_jsonl(path):
    try:
        with open(path, encoding="utf-8") as f:
            return [json.loads(line) for line in f if line.strip()]
    except FileNotFoundError:
        return []


def append_jsonl(path, row):
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")


# --- Richieste ------------------------------------------------------------------------------


def chat(url, model, system, user, temperature=0.3, max_tokens=400, key=None, extra=None,
         timeout=600):
    """Testo della risposta e metadati; solleva un'eccezione se il server non risponde."""
    body = {
        "model": model,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "stream": False,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
    }
    if extra:
        body.update(extra)
    req = urllib.request.Request(
        url.rstrip("/") + "/chat/completions",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    if key:
        req.add_header("Authorization", "Bearer " + key)
    start = time.time()
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        data = json.loads(resp.read())
    choice = data["choices"][0]
    return {
        "text": clean_text(choice["message"].get("content") or ""),
        "finish": choice.get("finish_reason"),
        "ms": int((time.time() - start) * 1000),
        "tokens": data.get("usage", {}).get("completion_tokens"),
    }


def clean_text(text):
    """Come `clean_text` in llm.rs: niente ragionamento, niente markdown, un solo paragrafo."""
    text = re.sub(r"<think>.*?</think>", "", text, flags=re.S)
    text = text.replace("**", "").replace("{", "(").replace("}", ")")
    text = " ".join(text.split())
    return text.strip("\"«» ")


def wait_ready(base, timeout=120):
    """Aspetta che llama-server abbia caricato il modello (GET /health = 200)."""
    start = time.time()
    while time.time() - start < timeout:
        try:
            with urllib.request.urlopen(base + "/health", timeout=2) as r:
                if r.status == 200:
                    return True
        except (urllib.error.URLError, ConnectionError, OSError):
            pass
        time.sleep(0.3)
    return False


# --- Controllo (copia di check.rs) ----------------------------------------------------------

SAN = re.compile(
    r"(?:O-O-O|O-O|\b[KQRBN][a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?|\b[a-h]x[a-h][1-8](?:=[QRBN])?)[+#]?"
)
SQUARE = re.compile(r"[a-h][1-8]")
ITALIAN = re.compile(r"\b[CADT][a-h]?[1-8]?x?[a-h][1-8]\b")
NUMBER = re.compile(r"\d+[.,]\d+\s?%?|\d+\s?%")

# Temi tattici e strutturali: si possono nominare solo se compaiono nei dati (Gemma 12B non lo
# fa mai, un modello piccolo li aggiunge a caso). Stessa tabella di `THEMES` in check.rs.
THEMES = [
    ("inchiodatura", r"inchiod"),
    ("forchetta", r"forchett"),
    ("di scoperta", r"di scoperta"),
    ("matto", r"\bmatt[oi]\b"),
    ("pedone passato", r"pedon[ei] passat"),
    ("pedone isolato", r"pedon[ei] isolat"),
    ("pedoni sospesi", r"pedoni sospesi"),
    ("doppio attacco", r"doppio attacco"),
    ("infilata", r"infilat"),
    ("traversa", r"traversa"),
    ("in presa", r"in presa"),
    ("arrocco", r"arrocc"),
    ("colonna aperta", r"colonn[ae] (?:[a-h] )?(?:semi)?apert"),
    ("avamposto", r"avampost"),
    ("coppia degli alfieri", r"coppia degli alfieri"),
    ("alfieri di colore contrario", r"colore contrario"),
    ("qualità", r"\bqualità\b"),
]
THEMES = [(name, re.compile(rx, re.IGNORECASE)) for name, rx in THEMES]

# Modello inceppato: lo stesso simbolo 5 volte di fila ("Bxh7+++++") o meno di 20 parole.
REPEATED = re.compile(r"([^\w\s])\1{4,}")
MIN_WORDS = 20

# Le risposte sono impersonali: niente seconda persona ("hai sbagliato", "il tuo piano").
# Stessa espressione di `second_person_re` in check.rs.
SECOND_PERSON = re.compile(
    r"\b(tu|tuo|tua|tuoi|tue|te|ti|hai|devi|puoi|dovresti|potresti|avresti|eri|avevi)\b",
    re.IGNORECASE,
)


def _num(s):
    return s.replace(",", ".").replace(" ", "")


def _lone_squares(text):
    out = []
    for m in SQUARE.finditer(text):
        before = text[m.start() - 1] if m.start() > 0 else ""
        after = text[m.end()] if m.end() < len(text) else ""
        if (before.isascii() and before.isalnum()) or before in ("x", "="):
            continue
        if after.isascii() and after.isalnum():
            continue
        out.append(m.group())
    return out


def check(data, answer):
    moves = {m.group().rstrip("+#") for m in SAN.finditer(data)}
    squares = {m.group() for m in SQUARE.finditer(data)}
    numbers = {_num(m.group()) for m in NUMBER.finditer(data)}
    issues = []

    def push(s):
        if s not in issues:
            issues.append(s)

    for m in ITALIAN.finditer(answer):
        push("notazione italiana: " + m.group())
    for m in SAN.finditer(answer):
        mv = m.group().rstrip("+#")
        if mv not in moves:
            push("mossa non nei dati: " + mv)
    for sq in _lone_squares(answer):
        if sq not in squares:
            push("casa non nei dati: " + sq)
    for m in NUMBER.finditer(answer):
        if _num(m.group()) not in numbers:
            push("numero non nei dati: " + m.group().strip())
    for name, rx in THEMES:
        if rx.search(answer) and not rx.search(data):
            push("tema non nei dati: " + name)
    m = SECOND_PERSON.search(answer)
    if m:
        push("seconda persona: " + m.group().lower())
    if REPEATED.search(answer):
        push("caratteri ripetuti")
    if len(answer.split()) < MIN_WORDS:
        push("risposta troppo breve")
    return issues


def repetition(answer):
    words = [w.lower() for w in answer.split()]
    if len(words) < 8:
        return 0.0
    grams = [" ".join(words[i:i + 4]) for i in range(len(words) - 3)]
    return 1.0 - len(set(grams)) / len(grams)


ENGLISH = {"the", "and", "is", "move", "white", "black", "this", "with", "to", "of", "your"}


def english_share(answer):
    words = re.findall(r"[a-zA-Z]+", answer.lower())
    if not words:
        return 0.0
    return sum(w in ENGLISH for w in words) / len(words)


def assess(prompt, text):
    """Misure di una risposta: problemi del controllo, ripetizioni, parole, inglese."""
    return {
        "issues": check(prompt["user"], text),
        "repetition": round(repetition(text), 3),
        "words": len(text.split()),
        "english": round(english_share(text), 3),
    }


MAX_TOKENS = {"move": 400, "aspect": 400, "lesson": 500, "group": 500, "opening": 500,
              "verify": 500}
