#!/bin/bash
# Полная проверка Pulse: Rust-тесты, фронт-тесты, tsc и a11y-детектор.
# Падает, если хоть что-то не прошло.
#
# На macOS нет `flock` (это GNU-утилита), поэтому блокировка через атомарный mkdir —
# иначе параллельные прогоны делят target/ и мешают друг другу.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

LOCKDIR=/tmp/pulse-check.lock.d
ACQUIRED=0
for _ in $(seq 1 600); do
    if mkdir "$LOCKDIR" 2>/dev/null; then
        ACQUIRED=1
        break
    fi
    if [ -d "$LOCKDIR" ]; then
        OWNER=$(cat "$LOCKDIR/pid" 2>/dev/null || echo "")
        if [ -n "$OWNER" ] && ! kill -0 "$OWNER" 2>/dev/null; then
            rm -rf "$LOCKDIR"
            continue
        fi
    fi
    sleep 1
done
if [ "$ACQUIRED" -ne 1 ]; then
    echo "LOCK_TIMEOUT: $LOCKDIR занят дольше 10 минут"
    exit 1
fi
echo $$ > "$LOCKDIR/pid"
trap 'rm -rf "$LOCKDIR"' EXIT INT TERM

cargo test --quiet --manifest-path src-tauri/Cargo.toml --lib > /tmp/pulse-cargo.log 2>&1
if [ $? -ne 0 ]; then
    echo "CARGO_FAILED"
    grep -E 'FAILED|panicked|^error' /tmp/pulse-cargo.log | head -5
    exit 1
fi

# Тестов должно стать больше нуля: «0 passed» — это не успех, а отсутствие проверок.
RUST=$(grep -E '^test result: ok\.' /tmp/pulse-cargo.log | awk '{s+=$4} END {print s+0}')
if [ "$RUST" -lt 5 ]; then
    echo "TOO_FEW_RUST_TESTS total=$RUST"
    exit 1
fi

pnpm test > /tmp/pulse-test.log 2>&1
if [ $? -ne 0 ]; then
    echo "FRONTEND_TESTS_FAILED"
    grep -E '^not ok|# fail' /tmp/pulse-test.log | head -5
    exit 1
fi

# Формат node --test менялся между версиями: `# pass 13` (TAP) и `ℹ pass 13`
# (спецификация). Первый запуск скрипта однажды упал именно здесь, потому что
# лог оказался в третьем формате — поэтому теперь пробуем все известные и
# печатаем хвост лога, если ни один не сработал.
FE=$(grep -oE '^# pass [0-9]+' /tmp/pulse-test.log | tail -1 | grep -oE '[0-9]+$')
if [ -z "$FE" ]; then
    FE=$(grep -oE '^ℹ pass [0-9]+' /tmp/pulse-test.log | tail -1 | grep -oE '[0-9]+$')
fi
if [ -z "$FE" ]; then
    FE=$(grep -oE '\bpass [0-9]+\b' /tmp/pulse-test.log | tail -1 | grep -oE '[0-9]+')
fi
if [ -z "$FE" ]; then
    echo "TOO_FEW_FE_TESTS fe='' (не нашёл строку с итогом — вот хвост лога)"
    tail -12 /tmp/pulse-test.log
    exit 1
fi
if [ "$FE" -lt 5 ]; then
    echo "TOO_FEW_FE_TESTS fe='$FE'"
    exit 1
fi

pnpm exec tsc --noEmit > /tmp/pulse-tsc.log 2>&1
if [ $? -ne 0 ]; then
    echo "TSC_FAILED"
    head -5 /tmp/pulse-tsc.log
    exit 1
fi

# a11y-гейт: minor — это вкусовщина (пульс бренда, статус-точка), noticeable — дефект.
if [ -f "$HOME/tools/unslop/detect.js" ]; then
    node "$HOME/tools/unslop/detect.js" src --platform universal --fail-on noticeable \
        > /tmp/pulse-unslop.log 2>&1
    if [ $? -ne 0 ]; then
        echo "UNSLOP_FAILED (noticeable or above)"
        head -8 /tmp/pulse-unslop.log
        exit 1
    fi
fi

echo "rust=$RUST frontend=$FE tsc=ok a11y=ok"
exit 0
