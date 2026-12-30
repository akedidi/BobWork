#!/usr/bin/env bash
# Run ICA Orchestrator validation pack against the live Bob Work app (AX + SQLite).
set -uo pipefail
# Do not use `set -e`: osascript / UI races should not abort the whole battery.

DB="/Users/aniskedidi/Library/Application Support/com.bobwork.desktop/database.sqlite"
REPORT_DIR="/Users/aniskedidi/Documents/perso/BOBWork/BobDesktop/docs"
REPORT="$REPORT_DIR/ica-plugin-validation-results.md"
mkdir -p "$REPORT_DIR"

PROMPTS=(
'1|Visualize|@plugin:visualize Crée un fichier HTML autonome chart-test.html avec un graphique ECharts en barres (revenus Jan–Juin fictifs). Preview dans la conversation, sans Chrome. Réponds brièvement.'
'2|Data analytics + Visualize|@plugin:data-analytics @plugin:visualize Analyse ces 6 mois de ventes fictives (Jan 42k, Fév 51k, Mar 48k, Avr 61k, Mai 55k, Juin 70k) : tendance, 3 insights, et génère un chart HTML analytics-test.html via Visualize (ECharts). Preview dans la conversation, sans Chrome. Réponds brièvement.'
'3|Cloud architect|@plugin:cloud-architect Dessine une architecture Azure simple : front web → API → AKS → Postgres. Livre un diagramme SVG professionnel dans le workspace. Réponds brièvement.'
'4|Designer|@plugin:ibm-agentic-designer Crée une maquette mobile d’une app de notes (liste + détail). Preview HTML dans la conversation et exporte aussi un fichier notes-app-test.sketch. Réponds brièvement.'
'5|PowerPoint|@plugin:bob-work-microsoft-powerpoint Crée une présentation pitch-ia-test.pptx de 5 slides sur « IA agentique en entreprise » (titre, problème, solution, bénéfices, next steps). Réponds brièvement.'
'6|Word|@plugin:bob-work-microsoft-word Rédige un brief d’une page brief-produit-test.docx pour une app de suivi de tâches (contexte, objectifs, utilisateurs, critères de succès). Réponds brièvement.'
'7|Chrome|@plugin:bob-work-chrome-control Ouvre https://example.com dans Chrome, confirme l’onglet actif (titre + URL), et résume en 3 puces. Réponds brièvement.'
'8|Plugin canvas|@skill:plugin-creator Crée un plugin canva-design-test-v2 qui reprend le skill de https://github.com/ComposioHQ/awesome-claude-skills/tree/master/canvas-design ainsi que les fonts du dépôt. Packaging Bob Work, sans interview longue. N’écrase pas un plugin existant. Réponds brièvement quand c’est prêt.'
'9|Skill file-organizer|@skill:skill-creator Crée le skill file-organizer-test-v2 à partir de https://github.com/ComposioHQ/awesome-claude-skills/blob/master/file-organizer/SKILL.md. N’écrase aucun skill existant. Réponds brièvement avec le chemin.'
'10|Skill learning-path|@skill:skill-creator Crée le skill learning-path-test-v2 qui conçoit des parcours d’apprentissage personnalisés et progressifs (objectif, niveau, contraintes, temps, exercices, critères de validation, ressources vérifiées, jamais de liens inventés). N’écrase aucun skill existant. Réponds brièvement avec le chemin.'
)

ensure_orchestrator_permissions() {
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "Bob Work"
    set frontmost to true
    key code 53
    delay 0.2
    set elems to entire contents of window 1
    set permBtn to missing value
    repeat with e in elems
      try
        if role of e is "AXPopUpButton" and (name of e as text) is "Task permissions" then
          set permBtn to e
          exit repeat
        end if
      end try
    end repeat
    if permBtn is missing value then return "no-perm-btn"
    click permBtn
    delay 0.5
    set toggled to {}
    set elems2 to entire contents of window 1
    repeat with e in elems2
      try
        if role of e is "AXCheckBox" then
          set n to name of e as text
          if (n starts with "Edit" or n starts with "Execute" or n starts with "Subagent" or n starts with "Subtask" or n starts with "Todo" or n starts with "MCP" or n starts with "Skill" or n starts with "Read") then
            try
              if (value of e as integer) is 0 then
                click e
                set end of toggled to (text 1 thru 8 of n)
                delay 0.12
              end if
            end try
          end if
        end if
      end try
    end repeat
    key code 53
    delay 0.2
    if (count of toggled) is 0 then return "perms-already-on"
    set AppleScript's text item delimiters to ","
    return "perms-enabled:" & (toggled as text)
  end tell
end tell
APPLESCRIPT
}

ensure_orchestrator() {
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "Bob Work"
    set frontmost to true
    key code 53
    delay 0.2

    set modeBtn to missing value
    set elems to entire contents of window 1
    repeat with e in elems
      try
        if role of e is "AXPopUpButton" then
          set n to name of e as text
          if n starts with "ICA mode:" then
            set modeBtn to e
            exit repeat
          end if
        end if
      end try
    end repeat
    if modeBtn is missing value then return "no-mode"
    set modeName to name of modeBtn as text
    if modeName contains "Orchestrator" then return "already-orchestrator"

    click modeBtn
    delay 0.5
    set clicked to false
    set elems2 to entire contents of window 1
    repeat with e in elems2
      try
        if (role of e as text) is "AXButton" then
          set n to name of e as text
          if n starts with "Orchestrator" then
            click e
            set clicked to true
            exit repeat
          end if
        end if
      end try
    end repeat
    delay 0.35
    key code 53
    delay 0.2

    set elems3 to entire contents of window 1
    repeat with e in elems3
      try
        if role of e is "AXPopUpButton" then
          set n to name of e as text
          if n starts with "ICA mode:" then
            if n contains "Orchestrator" then return "switched-orchestrator"
            return "still-" & n
          end if
        end if
      end try
    end repeat
    if clicked then return "switched-unconfirmed"
    return "orchestrator-option-missing"
  end tell
end tell
APPLESCRIPT
}

ensure_ica_runtime() {
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "Bob Work"
    set frontmost to true
    key code 53
    delay 0.2
    -- If model/reasoning popup is visible, ICA runtime is already active.
    set elems to entire contents of window 1
    repeat with e in elems
      try
        if role of e is "AXPopUpButton" then
          set n to ""
          try
            set n to name of e as text
          end try
          if n is "Model & reasoning" or n starts with "ICA mode:" then
            return "ica-already"
          end if
        end if
      end try
    end repeat
    set runtimeBtn to missing value
    repeat with e in elems
      try
        if role of e is "AXPopUpButton" then
          set n to ""
          try
            set n to name of e as text
          end try
          if n is "Agent runtime" then
            set runtimeBtn to e
            exit repeat
          end if
        end if
      end try
    end repeat
    if runtimeBtn is missing value then return "no-runtime"
    click runtimeBtn
    delay 0.4
    set elems2 to entire contents of window 1
    repeat with e in elems2
      try
        if role of e is "AXButton" then
          set n to name of e as text
          if n contains "ICA" then
            click e
            delay 0.35
            key code 53
            return "ica-selected"
          end if
        end if
      end try
    end repeat
    key code 53
    return "runtime-menu-closed"
  end tell
end tell
APPLESCRIPT
}

new_chat() {
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "Bob Work"
    set frontmost to true
    delay 0.3
    set elems to entire contents of window 1
    repeat with e in elems
      try
        if role of e is "AXStaticText" then
          set n to name of e as text
          if n is "New chat" then
            click e
            delay 0.7
            return "ok"
          end if
        end if
      end try
    end repeat
    keystroke "n" using {command down}
    delay 0.7
    return "cmd-n"
  end tell
end tell
APPLESCRIPT
}

send_prompt() {
  local prompt="$1"
  printf '%s' "$prompt" | pbcopy
  echo "send: osascript begin" >&2
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "Bob Work"
    set frontmost to true
    delay 0.25
    key code 53
    delay 0.1
    set ta to missing value
    -- Prefer last text area (composer); avoid full-tree walk when possible.
    try
      set tas to text areas of window 1
      if (count of tas) > 0 then set ta to item -1 of tas
    end try
    if ta is missing value then
      set elems to entire contents of window 1
      repeat with e in elems
        try
          if role of e is "AXTextArea" then set ta to e
        end try
      end repeat
    end if
    if ta is missing value then error "No text area"
    set focused of ta to true
    delay 0.2
    keystroke "a" using {command down}
    delay 0.06
    key code 51
    delay 0.06
    keystroke "v" using {command down}
    delay 0.5
    -- Contenteditable often exposes empty AX value — don't verify via AX.
    set sendBtn to missing value
    try
      set sendBtn to first button of window 1 whose name is "Send prompt"
    end try
    if sendBtn is missing value then
      -- Fallback: scan groups one level deep for Send prompt
      try
        repeat with g in groups of window 1
          try
            set sendBtn to first button of g whose name is "Send prompt"
            exit repeat
          end try
        end repeat
      end try
    end if
    if sendBtn is missing value then
      key code 36
    else
      click sendBtn
    end if
    return "sent"
  end tell
end tell
APPLESCRIPT
  local rc=$?
  echo "send: osascript end rc=$rc" >&2
  return $rc
}

latest_conversation() {
  sqlite3 "$DB" "SELECT id, title, date FROM conversations WHERE archived=0 ORDER BY date DESC LIMIT 1;"
}

assistant_reply() {
  local cid="$1"
  sqlite3 "$DB" "SELECT substr(replace(content, char(10), ' '), 1, 400) FROM messages WHERE conversation_id='$cid' AND author='assistant' ORDER BY created_at DESC LIMIT 1;"
}

assistant_count() {
  local cid="$1"
  sqlite3 "$DB" "SELECT count(*) FROM messages WHERE conversation_id='$cid' AND author='assistant';"
}

wait_for_reply() {
  local cid="$1"
  local before="$2"
  local timeout="${3:-420}"
  local start
  start=$(date +%s)
  local last_count="$before"
  local stable=0
  local iter=0
  while true; do
    iter=$((iter + 1))
    local now count running
    now=$(date +%s)
    if (( now - start > timeout )); then
      echo "TIMEOUT"
      return 1
    fi
    count=$(assistant_count "$cid" 2>/dev/null || echo 0)
    count=$(printf '%s' "$count" | tr -cd '0-9')
    [[ -z "$count" ]] && count=0
    running=$(sqlite3 "$DB" "SELECT count(*) FROM tasks WHERE conversation_id='$cid' AND state IN ('starting','running','queued');" 2>/dev/null || echo 1)
    running=$(printf '%s' "$running" | tr -cd '0-9')
    [[ -z "$running" ]] && running=1
    if (( iter % 5 == 1 )); then
      echo "wait: iter=$iter count=$count running=$running elapsed=$((now - start))s" >&2
    fi
    if (( count > before )); then
      if [[ "$count" == "$last_count" && "$running" == "0" ]]; then
        stable=$((stable + 1))
        if (( stable >= 2 )); then
          echo "OK"
          return 0
        fi
      else
        stable=0
      fi
      last_count="$count"
    fi
    sleep 3
  done
}

{
  echo "# ICA plugin validation results"
  echo
  echo "Started: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "Mode: ICA · Orchestrator (enforced via UI)"
  echo
} > "$REPORT"

echo "Starting validation of ${#PROMPTS[@]} prompts…"

for entry in "${PROMPTS[@]}"; do
  IFS='|' read -r num name prompt <<<"$entry"
  echo
  echo "=== [$num/10] $name ==="
  new_chat
  echo "runtime: $(ensure_ica_runtime || true)"
  mode_status=$(ensure_orchestrator || true)
  echo "mode: $mode_status"
  if [[ "$mode_status" != already-orchestrator && "$mode_status" != switched-orchestrator && "$mode_status" != switched-unconfirmed ]]; then
    echo "ABORT: could not enable Orchestrator ($mode_status)"
    {
      echo "## $num. $name"
      echo
      echo "- conversation: (aborted — mode=$mode_status)"
      echo
    } >> "$REPORT"
    continue
  fi
  echo "perms: $(ensure_orchestrator_permissions || true)"
  sleep 0.5
  before_info=$(latest_conversation)
  before_id=$(printf '%s' "$before_info" | cut -d'|' -f1)

  echo "send: start"
  if ! send_prompt "$prompt"; then
    echo "send: FAILED (osascript)"
    {
      echo "## $num. $name"
      echo
      echo "- conversation: (send failed)"
      echo
    } >> "$REPORT"
    continue
  fi
  echo "send: ok"
  sleep 3
  cid=$(PROMPT_NEEDLE="$prompt" python3 <<'PY'
import os, sqlite3
needle = os.environ["PROMPT_NEEDLE"][:60]
db = sqlite3.connect("/Users/aniskedidi/Library/Application Support/com.bobwork.desktop/database.sqlite")
row = db.execute(
    "SELECT conversation_id FROM messages WHERE author='user' AND content LIKE ? ORDER BY created_at DESC LIMIT 1",
    (f"%{needle}%",),
).fetchone()
print(row[0] if row else "")
PY
)
  if [[ -z "$cid" ]]; then
    echo "send: needle not in DB — retry once"
    sleep 1
    send_prompt "$prompt" || true
    sleep 3
    cid=$(PROMPT_NEEDLE="$prompt" python3 <<'PY'
import os, sqlite3
needle = os.environ["PROMPT_NEEDLE"][:60]
db = sqlite3.connect("/Users/aniskedidi/Library/Application Support/com.bobwork.desktop/database.sqlite")
row = db.execute(
    "SELECT conversation_id FROM messages WHERE author='user' AND content LIKE ? ORDER BY created_at DESC LIMIT 1",
    (f"%{needle}%",),
).fetchone()
print(row[0] if row else "")
PY
)
  fi
  if [[ -z "$cid" ]]; then
    cid=$(printf '%s' "$(latest_conversation)" | cut -d'|' -f1)
    echo "send: WARN using latest conversation fallback"
  fi
  title=$(sqlite3 "$DB" "SELECT title FROM conversations WHERE id='$cid';" 2>/dev/null || echo "?")
  echo "Conversation: $cid ($title)"

  # Inline wait — avoid function + redirect quirks killing the battery mid-run.
  wait_status="TIMEOUT"
  wait_start=$(date +%s)
  wait_last=0
  wait_stable=0
  wait_iter=0
  while true; do
    wait_iter=$((wait_iter + 1))
    wait_now=$(date +%s)
    if (( wait_now - wait_start > 480 )); then
      break
    fi
    wait_count=$(sqlite3 "$DB" "SELECT count(*) FROM messages WHERE conversation_id='$cid' AND author='assistant';" 2>/dev/null || echo 0)
    wait_count=${wait_count:-0}
    wait_running=$(sqlite3 "$DB" "SELECT count(*) FROM tasks WHERE conversation_id='$cid' AND state IN ('starting','running','queued');" 2>/dev/null || echo 1)
    wait_running=${wait_running:-1}
    if (( wait_iter % 5 == 1 )); then
      echo "wait: iter=$wait_iter count=$wait_count running=$wait_running elapsed=$((wait_now - wait_start))s"
    fi
    if (( wait_count > 0 )); then
      if [[ "$wait_count" == "$wait_last" && "$wait_running" == "0" ]]; then
        wait_stable=$((wait_stable + 1))
        if (( wait_stable >= 2 )); then
          wait_status="OK"
          break
        fi
      else
        wait_stable=0
      fi
      wait_last=$wait_count
    fi
    sleep 3
  done
  status=$wait_status
  reply=$(assistant_reply "$cid" || true)
  task_state=$(sqlite3 "$DB" "SELECT state FROM tasks WHERE conversation_id='$cid' ORDER BY created_at DESC LIMIT 1;" 2>/dev/null || true)
  final_title=$(sqlite3 "$DB" "SELECT title FROM conversations WHERE id='$cid';")

  {
    echo "## $num. $name"
    echo
    echo "- conversation: \`$cid\`"
    echo "- title: $final_title"
    echo "- task state: ${task_state:-unknown}"
    echo "- wait: ${status:-unknown}"
    echo "- assistant (truncated): ${reply:-"(none)"}"
    echo
  } >> "$REPORT"

  echo "Result: title=$final_title state=${task_state:-?} wait=$status"
  echo "Reply: ${reply:0:180}"
  sleep 2
done

echo
echo "Report → $REPORT"
