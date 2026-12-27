#!/bin/bash
# Постинг-шаг сборки Pulse: ставит LSUIElement в Info.plist собранного бандла.
#
# Почему вручную: tauri-utils 2.11 не умеет добавлять произвольные ключи в
# Info.plist (в BundleConfig/MacConfig нет поля infoPlist), а без LSUIElement
# приложение живёт в Dock, а не в меню-баре. На macOS 26 (Tahoe) статус-элемент
# при этом может не отображаться вовсе.
#
# Вызов: scripts/postbuild.sh <путь-к-bundle>  (по умолчанию — стандартный путь)
set -euo pipefail

BUNDLE="${1:-$HOME/projects/sys-monitor/src-tauri/target/release/bundle/macos/Pulse.app}"
PLIST="$BUNDLE/Contents/Info.plist"

if [ ! -f "$PLIST" ]; then
  echo "postbuild: нет $PLIST — пропускаю" >&2
  exit 0
fi

if /usr/libexec/PlistBuddy -c "Print :LSUIElement" "$PLIST" >/dev/null 2>&1; then
  echo "postbuild: LSUIElement уже есть"
else
  /usr/libexec/PlistBuddy -c "Add :LSUIElement bool true" "$PLIST"
  echo "postbuild: LSUIElement=true добавлен"
fi

# Проверка
VAL=$(/usr/libexec/PlistBuddy -c "Print :LSUIElement" "$PLIST" 2>/dev/null || echo "?")
echo "postbuild: LSUIElement = $VAL"
