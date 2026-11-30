#!/bin/zsh
# Specializzazione dell'AI integrata (fork): allenamento LoRA con MLX sul Mac, unione degli
# adattatori nei pesi originali, conversione in GGUF (script di llama.cpp) e quantizzazione.
#
#   ROOT=/Volumes/SSD/EnCroissant-AI BASE=models/hf/Qwen3.5-0.8B EPOCHS=2 NAME=scacchi-v1 \
#     scripts/ai-locale/train.sh
#
# Prima scaricare Gemma da LM Studio (`lms unload --all`): l'allenamento usa 3-4 GB.
# Cartelle sotto ROOT: tools/venv (mlx-lm), tools/venv-convert (torch, gguf), tools/llama-src
# (sorgenti di llama.cpp della stessa versione dell'app), bin/llama-*/ (llama-quantize),
# data/train (train.jsonl e valid.jsonl di build_train.py).
set -euo pipefail

HERE=${0:A:h}
ROOT=${ROOT:-/Volumes/SSD/EnCroissant-AI}
BASE=$ROOT/${BASE:-models/hf/Qwen3.5-0.8B}
DATA=$ROOT/${DATA:-data/train}
EPOCHS=${EPOCHS:-2}
NAME=${NAME:-scacchi-$(date +%Y%m%d-%H%M)}
RUN=$ROOT/runs/$NAME
QUANT=${QUANT:-Q4_K_M}
LLAMA_BIN=$(ls -d $ROOT/bin/llama-b* | tail -1)

mkdir -p $RUN
echo "== allenamento ($EPOCHS epoche) in $RUN"
$ROOT/tools/venv/bin/python $HERE/train_lora.py --model $BASE --data $DATA \
  --out $RUN/adapters --epochs $EPOCHS 2>&1 | grep --line-buffered -v Warning | tee $RUN/train.log

echo "== unione degli adattatori nei pesi originali"
$ROOT/tools/venv/bin/python $HERE/merge_lora.py --base $BASE --adapters $RUN/adapters \
  --out $RUN/merged

echo "== conversione in GGUF"
$ROOT/tools/venv-convert/bin/python $ROOT/tools/llama-src/convert_hf_to_gguf.py $RUN/merged \
  --outtype f16 --outfile $RUN/model-f16.gguf 2>&1 | grep -vE "Writing:" | tail -2

echo "== quantizzazione $QUANT"
(cd $LLAMA_BIN && ./llama-quantize $RUN/model-f16.gguf $RUN/$NAME-$QUANT.gguf $QUANT 2>&1 | tail -1)
rm -f $RUN/model-f16.gguf
ls -la $RUN/$NAME-$QUANT.gguf
shasum -a 256 $RUN/$NAME-$QUANT.gguf
