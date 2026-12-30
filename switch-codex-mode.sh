#!/bin/bash
# Author: Anis Kedidi
# Personal Codex provider switcher

set -euo pipefail

CODEX_DIR="$HOME/.codex"
CONFIG_FILE="$CODEX_DIR/config.toml"
KEY_FILE="$CODEX_DIR/custom-api.key"
LEGACY_ENV_FILE="$CODEX_DIR/.env"

CUSTOM_PROVIDER_ID="custom_api"
CUSTOM_PROVIDER_NAME="Custom API"
CUSTOM_ENV_NAME="CODEX_CUSTOM_API_KEY"
LEGACY_ENV_NAME="IBM_SERVICES_ESSENTIALS_API_KEY"
DEFAULT_BASE_URL="https://api.servicesessentials.ibm.com/v1"

CUSTOM_SECTION="[model_providers.${CUSTOM_PROVIDER_ID}]"
LEGACY_SECTION="[model_providers.ibm_services_essentials]"

mkdir -p "$CODEX_DIR"
touch "$CONFIG_FILE"
chmod 600 "$CONFIG_FILE"

timestamp() {
  date '+%Y%m%d-%H%M%S'
}

backup_file() {
  local source_file="$1"
  local label="$2"

  if [[ -f "$source_file" ]]; then
    cp -p "$source_file" "$CODEX_DIR/$(basename "$source_file").${label}-backup-$(timestamp)"
  fi
}

make_temp_file() {
  mktemp "$CODEX_DIR/.switch-codex-mode.XXXXXX"
}

read_provider_url() {
  local section="$1"

  awk -v target="$section" '
    /^[[:space:]]*\[/ {
      current = $0
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", current)
      inside = (current == target)
      next
    }
    inside && /^[[:space:]]*base_url[[:space:]]*=/ {
      value = $0
      sub(/^[^=]*=[[:space:]]*/, "", value)
      sub(/[[:space:]]*#.*$/, "", value)
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", value)
      if (value ~ /^".*"$/) {
        sub(/^"/, "", value)
        sub(/"$/, "", value)
      }
      print value
      exit
    }
  ' "$CONFIG_FILE"
}

current_base_url() {
  local value

  value="$(read_provider_url "$CUSTOM_SECTION")"
  if [[ -z "$value" ]]; then
    value="$(read_provider_url "$LEGACY_SECTION")"
  fi
  if [[ -z "$value" ]]; then
    value="$DEFAULT_BASE_URL"
  fi

  printf '%s\n' "$value"
}

validate_base_url() {
  local value="$1"

  case "$value" in
    http://*|https://*) ;;
    *)
      echo "Error: the Base URL must start with http:// or https://." >&2
      return 1
      ;;
  esac

  case "$value" in
    *' '*|*$'\t'*|*'"'*|*'\'*|*'#'*)
      echo "Error: the Base URL contains unsupported characters." >&2
      return 1
      ;;
  esac
}

set_root_provider() {
  local provider_id="$1"
  local temp_file
  temp_file="$(make_temp_file)"

  awk -v provider="$provider_id" '
    BEGIN {
      in_root = 1
      inserted = 0
    }
    /^[[:space:]]*\[/ {
      if (in_root && !inserted) {
        print "model_provider = \"" provider "\""
        inserted = 1
      }
      in_root = 0
    }
    {
      if (in_root && $0 ~ /^[[:space:]]*(model_provider|model_catalog_json|openai_base_url)[[:space:]]*=/) {
        next
      }

      print

      if (in_root && !inserted && $0 ~ /^[[:space:]]*model[[:space:]]*=/) {
        print "model_provider = \"" provider "\""
        inserted = 1
      }
    }
    END {
      if (in_root && !inserted) {
        print "model_provider = \"" provider "\""
      }
    }
  ' "$CONFIG_FILE" > "$temp_file"

  chmod 600 "$temp_file"
  mv "$temp_file" "$CONFIG_FILE"
}

write_custom_provider() {
  local base_url="$1"
  local temp_file
  local escaped_key_file
  temp_file="$(make_temp_file)"

  escaped_key_file="${KEY_FILE//\\/\\\\}"
  escaped_key_file="${escaped_key_file//\"/\\\"}"

  awk -v target="$CUSTOM_SECTION" -v prefix="[model_providers.${CUSTOM_PROVIDER_ID}." '
    /^[[:space:]]*\[/ {
      header = $0
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", header)

      if (header == target || index(header, prefix) == 1) {
        skipping = 1
        next
      }

      skipping = 0
    }

    !skipping { print }
  ' "$CONFIG_FILE" > "$temp_file"

  printf '\n%s\n' "$CUSTOM_SECTION" >> "$temp_file"
  printf 'name = "%s"\n' "$CUSTOM_PROVIDER_NAME" >> "$temp_file"
  printf 'base_url = "%s"\n' "$base_url" >> "$temp_file"
  printf 'wire_api = "responses"\n' >> "$temp_file"

  printf '\n[model_providers.%s.auth]\n' "$CUSTOM_PROVIDER_ID" >> "$temp_file"
  printf 'command = "/bin/cat"\n' >> "$temp_file"
  printf 'args = ["%s"]\n' "$escaped_key_file" >> "$temp_file"
  printf 'refresh_interval_ms = 0\n' >> "$temp_file"

  chmod 600 "$temp_file"
  mv "$temp_file" "$CONFIG_FILE"
}

save_api_key() {
  local api_key="$1"
  local old_umask

  old_umask="$(umask)"
  umask 077
  printf '%s\n' "$api_key" > "$KEY_FILE"
  umask "$old_umask"
  chmod 600 "$KEY_FILE"
}

read_legacy_key() {
  local key_name
  local value

  [[ -f "$LEGACY_ENV_FILE" ]] || return 1

  for key_name in "$CUSTOM_ENV_NAME" "$LEGACY_ENV_NAME"; do
    value="$(awk -v key="$key_name" '
      $0 ~ "^[[:space:]]*(export[[:space:]]+)?" key "=" {
        value = $0
        sub("^[[:space:]]*(export[[:space:]]+)?" key "=", "", value)
        print value
        exit
      }
    ' "$LEGACY_ENV_FILE")"

    if [[ -n "$value" ]]; then
      printf '%s\n' "$value"
      return 0
    fi
  done

  return 1
}

migrate_legacy_key_if_needed() {
  local legacy_value

  if [[ -s "$KEY_FILE" ]]; then
    chmod 600 "$KEY_FILE"
    return 0
  fi

  if ! legacy_value="$(read_legacy_key)"; then
    return 1
  fi

  save_api_key "$legacy_value"
  unset legacy_value
}

select_account_mode() {
  backup_file "$CONFIG_FILE" "account"
  set_root_provider "openai"
}

select_custom_mode() {
  local base_url="$1"
  local api_key="$2"

  if [[ -n "$api_key" ]]; then
    backup_file "$KEY_FILE" "custom"
    save_api_key "$api_key"
  elif ! migrate_legacy_key_if_needed; then
    echo "Error: no saved API key was found. Run the script again and enter a key." >&2
    return 1
  fi

  backup_file "$CONFIG_FILE" "custom"
  write_custom_provider "$base_url"
  set_root_provider "$CUSTOM_PROVIDER_ID"
}

restart_chatgpt() {
  local answer

  echo
  read -r -p "Restart ChatGPT now? [y/N]: " answer
  case "$answer" in
    y|Y|yes|YES)
      if [[ "$(uname -s)" != "Darwin" ]]; then
        echo "The automatic restart is only available on macOS."
        return 0
      fi
      osascript -e 'tell application "ChatGPT" to quit' >/dev/null 2>&1 || true
      sleep 2
      open -a ChatGPT
      ;;
    *)
      echo "Restart ChatGPT later to apply the change in the desktop app."
      ;;
  esac
}

echo "Choose the Codex mode:"
echo "  1) Active ChatGPT account"
echo "  2) Custom API"
echo
read -r -p "Selection [1-2]: " choice

case "$choice" in
  1)
    select_account_mode
    echo
    echo "Selected mode: active ChatGPT account."
    restart_chatgpt
    ;;

  2)
    saved_base_url="$(current_base_url)"
    echo
    echo "Current Base URL: $saved_base_url"
    read -r -p "New Base URL [Enter = keep current]: " base_url
    if [[ -z "$base_url" ]]; then
      base_url="$saved_base_url"
    fi
    base_url="${base_url%/}"
    validate_base_url "$base_url"

    echo
    read -r -p "New API key [visible; Enter = keep saved key]: " api_key

    select_custom_mode "$base_url" "$api_key"
    unset api_key

    echo
    echo "Selected mode: custom API."
    echo "Base URL: $base_url"
    restart_chatgpt
    ;;

  *)
    echo "Invalid selection. Run the script again and choose 1 or 2." >&2
    exit 2
    ;;
esac
