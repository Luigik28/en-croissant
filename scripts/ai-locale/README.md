# AI integrata: valutazione e specializzazione (fork)

Strumenti per il modello dell'**AI integrata** (fornitore "AI integrata (scacchi)" nella pagina
Intelligenza artificiale). L'app scarica `llama-server` di llama.cpp e il modello GGUF e li
avvia da sola (`src-tauri/src/coach/local/`). Qui si prepara quel modello.

Il principio resta quello del Coach: Stockfish e il codice calcolano, il modello spiega solo i
fatti ricevuti. "Specializzato negli scacchi" vuol dire allenato sui **nostri prompt** (stesso
formato, stesso italiano), non sul calcolo delle varianti.

## Cartella di lavoro

Tutto sta fuori dal repo, sull'SSD esterno (`ROOT=/Volumes/SSD/EnCroissant-AI`):

| Cartella | Contenuto |
|---|---|
| `bin/llama-b12849/` | llama.cpp per Mac Apple Silicon (stessa versione dell'app), con `llama-server` e `llama-quantize` |
| `models/` | modelli GGUF candidati; `models/hf/` pesi originali (Hugging Face) |
| `data/src/` | **copie** di `study.db` e `coach_analysis.db` (mai gli originali) |
| `data/prompts.jsonl` | prompt esportati; `data/train/` dati di allenamento |
| `runs/` | risposte dei modelli, allenamenti, GGUF prodotti |
| `tools/` | `uv`, Python 3.12, `venv` (mlx-lm), `venv-convert` (torch, gguf), sorgenti di llama.cpp |

I dati di allenamento vengono dalle partite dell'utente: **restano qui e non si pubblicano**.
Si pubblica solo il modello finale.

## Passi

1. **Prompt veri**, senza nomi dei giocatori (test Rust `study/dataset.rs`). Le partite con
   `game_id % 10 == 0` e il gruppo "eval" sono di valutazione e restano fuori dall'allenamento.

   ```sh
   cd src-tauri && mkdir -p ../dist && STUDY_DB=$ROOT/data/src/study.db \
     ARCHIVE=$ROOT/data/src/coach_analysis.db OUT=$ROOT/data \
     cargo test --no-default-features export_prompts -- --ignored --nocapture
   ```

2. **Valutazione** di un modello GGUF: `evaluate.py` avvia `llama-server` con le impostazioni
   dell'app; `report.py` confronta i modelli. Il controllo (`aitools.check`, copia di
   `src-tauri/src/coach/check.rs`) segnala mosse, case e numeri che non sono nei dati, i temi
   (inchiodatura, forchetta, matto, pedone passato, colonna aperta...) nominati senza che i dati
   li contengano, la notazione italiana dei pezzi, la seconda persona (le risposte sono
   impersonali: «è una mossa sbagliata», non «hai sbagliato») e le ripetizioni. Gemma 12B non nomina mai un
   tema assente dai dati; un modello piccolo sì, ed è l'errore più insidioso perché la frase
   resta credibile. Dopo una modifica del controllo, `report.py --prompts data/prompts.jsonl`
   ricalcola i problemi sulle risposte già salvate.

   ```sh
   python3 evaluate.py --server $ROOT/bin/llama-b12849/llama-server --gguf modello.gguf \
     --prompts $ROOT/data/prompts.jsonl --out $ROOT/runs/nome.jsonl --limit 40 \
     --server-args "--reasoning-budget 0"
   python3 report.py $ROOT/runs/*.jsonl
   ```

3. **Risposte del maestro** (Gemma 12B in LM Studio, ragionamento spento), riprendibili:

   ```sh
   python3 generate.py --prompts $ROOT/data/prompts.jsonl --split train \
     --out $ROOT/data/gemma-train.jsonl --url http://localhost:1234/v1 \
     --model google/gemma-4-12b-qat --extra '{"reasoning_effort": "none"}' --workers 3
   ```

4. **Dati di allenamento**: solo le risposte che passano il controllo.

   ```sh
   python3 build_train.py --prompts $ROOT/data/prompts.jsonl \
     --teacher $ROOT/data/gemma-train.jsonl --out $ROOT/data/train
   ```

5. **Allenamento, unione e conversione** (scaricare prima Gemma: `lms unload --all`):

   ```sh
   BASE=models/hf/Qwen3.5-2B CHUNK=48 QUANT="Q4_K_M IQ4_XS Q3_K_M" NAME=scacchi-2b ./train.sh
   ```

   - `train_lora.py`: LoRA con MLX. Il prompt passa nel modello senza gradienti e la perdita
     conta solo la risposta. Con `mlx_lm lora` gli strati GatedDeltaNet di Qwen 3.5
     chiederebbero circa 6 GB ogni 1.000 token, oltre il limite della GPU di un Mac da 16 GB.
     Anche la risposta si calcola a pezzi di circa 96 token (`--chunk`): il calcolo all'indietro
     costa circa 43 MB per token di risposta (19 GB per 400 token, con il Mac in swap e poi
     l'errore "Insufficient Memory"); a pezzi il picco resta sotto i 6,5 GB. Tra un pezzo e
     l'altro lo stato passa come costante (truncated backpropagation through time).
   - `merge_lora.py`: aggiunge le correzioni LoRA ai pesi **originali**. `mlx_lm fuse` salva i
     pesi nella disposizione interna di MLX (normalizzazioni +1, convoluzioni ruotate), che lo
     script di conversione di llama.cpp rovina.
   - `convert_hf_to_gguf.py` di llama.cpp (stessa versione dell'app) e `llama-quantize` a
     Q4_K_M.

6. **Nuova valutazione** con il passo 2 (anche `--shuffle --kinds move`, che include le mosse
   buone), poi pubblicazione del GGUF in una Release di GitHub (licenza Apache 2.0 allegata, note
   senza dati personali) e aggiornamento di indirizzo, impronta SHA-256, dimensione e id in
   `src-tauri/src/coach/local/files.rs`. Il test `local_ai_real` scarica dalla Release e chiede
   la spiegazione di una mossa con il prompt vero del Coach.

## Scelte

- Base: **Qwen 3.5 2B** (Apache 2.0), dalla versione v2. Stessa famiglia, stesso tokenizer e
  stesso formato di chat del primo modello (Qwen 3.5 0,8B), quindi stessi dati e stessi script.
  Scartati: Qwen 2.5 0,5B (gira in tondo), Granite 4.0 H 1B (3,5 volte più lento), Qwen3 1,7B
  (generazione precedente), Gemma 4 E2B (5,1 miliardi di parametri, circa 3 GB a 4 bit),
  LFM2.5 1.2B (niente italiano, licenza propria), Llama 3.2 e Gemma 3 (licenze proprie).
- Quantizzazione IQ4_XS con matrice d'importanza (`llama-imatrix` sui testi di allenamento):
  1,24 GB, il miglior equilibrio tra Q4_K_M (1,32 GB) e Q3_K_M (1,14 GB, a volte confonde i
  concetti).
- Maestro: Gemma 4 12B, licenza Apache 2.0: si può usare per allenare altri modelli.

## Risultati (novembre 2026)

Modelli pubblicati (Release del fork, `--latest=false`):
- **scacchi-v2** (Release `ai-scacchi-v2`, `scacchi-v2-IQ4_XS.gguf`, 1,24 GB), in uso nell'app.
  Allenamento `runs/scacchi-2b` sull'SSD: 2 epoche, 442 aggiornamenti, 115 minuti, pezzi da 48
  token, picco di 6,7 GB; perdita di validazione da 1,27 a 0,44.
- **scacchi-v1** (Release `ai-scacchi-v1`, `scacchi-v1-Q4_K_M.gguf`, 547 MB), il primo.
  Allenamento `runs/scacchi-v2` sull'SSD (il nome della cartella viene da un tentativo
  precedente): 2 epoche in 79 minuti, picco di 6,4 GB; perdita di validazione da 1,57 a 0,48.

Entrambi su 1.767 risposte di Gemma (1.050 mosse, circa 200 per tipo del piano di studi).
Risposte con problemi sui 119 prompt di valutazione (partite escluse dall'allenamento; le
risposte ripetitive contano come problemi). "Giudizi inventati": spiegazioni di mosse con un
giudizio ("vantaggio netto", "equilibrio"...) assente dai dati, indizio di confusione su chi sta
meglio.

| Modello | File | RAM | Tutte | Mosse | Gruppi | Con il 2° tentativo | Giudizi inventati | s/mossa |
|---|---|---|---|---|---|---|---|---|
| Qwen 3.5 0,8B di base | 533 MB | | 65% | 98% | 59% | | 52% | 0,8 |
| scacchi-v1 (0,8B Q4_K_M) | 547 MB | 0,86 GB | 18% | 12% | 41% | 8% | 8% | 1,0 |
| Qwen 3.5 2B di base | 1.281 MB | | 18% | 22% | 18% | | 48% | 2,2 |
| scacchi-2b Q4_K_M | 1.323 MB | 1,57 GB | 5% | 5% | 18% | 0% | 0% | 1,9 |
| **scacchi-v2 (2B IQ4_XS)** | 1.240 MB | 1,50 GB | **4%** | 5% | 6% | **2%** | 2% | 1,8 |
| scacchi-2b Q3_K_M | 1.139 MB | | 4% | 0% | 24% | 2% | 0% | 1,6 |
| Gemma 4 12B | 6,7 GB | | 1% | 0% | 0% | | 0% | 29 |

I gruppi di partite sono solo 17 prompt: le differenze tra le quantizzazioni del 2B rientrano nel
caso. Rilette a mano, le spiegazioni del 2B riconoscono forchette e pezzi persi dove scacchi-v1
sbagliava, ma ogni tanto confondono ancora chi è in vantaggio. Il controllo automatico non vede
i ragionamenti sbagliati.

Una regola sui giudizi è stata scartata per il controllo dell'app: Gemma stessa usa un giudizio
assente dai dati nel 2% delle risposte, quasi sempre in modo legittimo ("tornare in
equilibrio").
