#!/usr/bin/env python3
"""Validate plugins/ancs-otp/plugin.json against the API 3 contract.

This mirrors the relevant checks in rust/crates/nekodrop-contracts/src/plugin_manifest.rs
and scripts/pack-plugin.ps1 without compiling Rust. Run from the repository root:

    python -X utf8 plugins/ancs-otp/scripts/validate_manifest.py plugins/ancs-otp/plugin.json
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path

ID_RE = re.compile(r"^[a-z0-9][a-z0-9.-]{2,63}$")
VERSION_RE = re.compile(r"^\d{1,4}(\.\d{1,4}){1,3}$")
KEY_RE = re.compile(r"^[A-Za-z][A-Za-z0-9_]{0,31}$")
ENTRY_RE = re.compile(r"^[A-Za-z0-9_.\-/\\]{1,120}$")
ALLOWED_PERMISSIONS = {
    "lan", "send-files", "receive-files", "notify", "open-url", "clipboard",
    "internet", "bluetooth", "ancs", "wifi", "local-apps", "clipboard-read",
    "dialog", "service-state", "send-urls", "network-events", "ui-bar", "ui-menu",
}
EXPECTED_PERMISSIONS = [
    "bluetooth", "ancs", "clipboard", "notify", "ui-bar", "ui-menu",
]
REQUIRED_SETTINGS = {
    "forwardMode": ("choice", "otp_only"),
    "autoCopy": ("switch", True),
    "notifyOnOtp": ("switch", True),
    "maskInNotify": ("switch", False),
    "smsOnly": ("switch", True),
    "displaySeconds": ("number", 45),
    "deviceAddress": ("text", ""),
}


def check(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


def texts(value: object, field: str, required: bool = True) -> dict[str, str]:
    check(isinstance(value, dict), f"{field} must be an object of languages")
    out: dict[str, str] = {}
    for language, text in value.items():
        if isinstance(text, str) and text.strip():
            out[language] = text.strip()
        else:
            raise AssertionError(f"{field}.{language} must be a non-empty string")
    if required:
        check(bool(out), f"{field} is required")
    for language, text in out.items():
        check(len(text) <= 400, f"{field}.{language} exceeds 400 characters")
    return out


def validate(path: Path) -> None:
    raw = path.read_text(encoding="utf-8-sig")
    manifest = json.loads(raw)
    check(isinstance(manifest, dict), "plugin.json must be an object")

    check(manifest.get("api") == 3, "api must be 3")
    plugin_id = manifest.get("id")
    check(isinstance(plugin_id, str) and ID_RE.fullmatch(plugin_id) is not None,
          "id must be 3-64 of a-z 0-9 . -")
    check(not (plugin_id.startswith("org.nekodrop.") and not plugin_id.startswith("org.nekodrop.sample.")),
          "org.nekodrop. is reserved")
    check(plugin_id == "ancs-otp", "unexpected plugin id")

    version = manifest.get("version")
    check(isinstance(version, str) and VERSION_RE.fullmatch(version) is not None,
          "version must look like 1.2.3")
    cargo_toml = path.parent / "Cargo.toml"
    if cargo_toml.is_file():
        m = re.search(r'^version\s*=\s*"([^"]+)"', cargo_toml.read_text(encoding="utf-8"), re.M)
        check(m is not None and m.group(1) == version,
              f"plugin.json version ({version}) must match Cargo.toml")
    check(manifest.get("minNekodrop") == "3.6.0", "minNekodrop must be 3.6.0")
    check(manifest.get("kind") == "integration", "kind must be integration")
    check(manifest.get("category") == "tool", "category must be tool")

    name = texts(manifest.get("name"), "name")
    description = texts(manifest.get("description"), "description")
    for language in ("en", "zh"):
        check(language in name, f"name.{language} is required")
        check(language in description, f"description.{language} is required")

    entry = manifest.get("entry")
    check(isinstance(entry, dict), "entry must be an object")
    check(entry.get("type") == "exe", "entry.type must be exe")
    program = entry.get("program")
    check(isinstance(program, str) and program.lower().endswith(".exe"), "entry.program must be an .exe")
    check(ENTRY_RE.fullmatch(program) is not None and ".." not in program and ":" not in program
          and not program.startswith(("/", "\\")), "entry.program must stay inside the plugin folder")
    check(program == "nekodrop-ancs-otp.exe", "unexpected entry.program")
    check(entry.get("args", []) == [], "entry.args must be []")

    permissions = manifest.get("permissions")
    check(isinstance(permissions, list) and all(isinstance(p, str) for p in permissions),
          "permissions must be a list of strings")
    check(len(permissions) == len(set(permissions)), "permissions must be unique")
    check(set(permissions) <= ALLOWED_PERMISSIONS, "unknown permission")
    check(permissions == EXPECTED_PERMISSIONS, f"permissions must be exactly {EXPECTED_PERMISSIONS}")
    check("ancs" in permissions and "bluetooth" in permissions, "ancs requires bluetooth")
    check(not (set(permissions) & {"lan", "internet", "send-files", "receive-files"}),
          "forbidden network/file-transfer permission declared")
    check(manifest.get("firewall") == [], "firewall must be []")
    check("capabilities" not in manifest, "capabilities should not be declared for this plugin")

    settings = manifest.get("settings")
    check(isinstance(settings, list) and len(settings) <= 20, "at most 20 settings")
    seen_keys: set[str] = set()
    found: dict[str, dict] = {}
    for setting in settings:
        check(isinstance(setting, dict), "each setting must be an object")
        key = setting.get("key")
        check(isinstance(key, str) and KEY_RE.fullmatch(key) is not None, f"bad setting key {key!r}")
        check(key not in seen_keys, f"duplicate setting {key}")
        seen_keys.add(key)
        kind = setting.get("type")
        check(kind in {"switch", "text", "number", "choice", "folder", "secret"},
              f"setting {key}: unknown type")
        texts(setting.get("label"), f"settings.{key}.label")
        if "hint" in setting:
            texts(setting.get("hint"), f"settings.{key}.hint", required=False)
        max_length = setting.get("maxLength", 200)
        check(isinstance(max_length, int) and not isinstance(max_length, bool) and 1 <= max_length <= 2000,
              f"setting {key}: bad maxLength")
        if kind == "number":
            low = setting.get("min", 0)
            high = setting.get("max")
            for bound in (low, high):
                check(bound is None or (isinstance(bound, (int, float)) and not isinstance(bound, bool)
                                        and math.isfinite(bound)), f"setting {key}: bad bound")
            default = setting.get("default")
            check(isinstance(default, (int, float)) and not isinstance(default, bool)
                  and math.isfinite(default), f"setting {key}: numeric default required")
            check(default >= low and (high is None or default <= high),
                  f"setting {key}: default outside range")
        elif kind == "switch":
            check(isinstance(setting.get("default"), bool), f"setting {key}: switch default must be bool")
        elif kind == "choice":
            options = setting.get("options")
            check(isinstance(options, list) and 1 <= len(options) <= 20,
                  f"setting {key}: choice needs 1-20 options")
            values: set[str] = set()
            for option in options:
                check(isinstance(option, dict), f"setting {key}: option must be an object")
                val = option.get("value")
                check(isinstance(val, str) and 1 <= len(val) <= 64 and val not in values,
                      f"setting {key}: bad option value {val!r}")
                values.add(val)
                opt_labels = texts(option.get("label"), f"settings.{key}.options.{val}.label")
                for language in ("en", "zh"):
                    check(language in opt_labels, f"settings.{key}.options.{val}.label.{language} is required")
            default = setting.get("default")
            check(isinstance(default, str) and default in values,
                  f"setting {key}: choice default {default!r} must match an option value")
        elif kind in {"text", "secret", "folder"}:
            default = setting.get("default", "")
            check(isinstance(default, str) and len(default) <= max_length,
                  f"setting {key}: default must fit maxLength")
        found[key] = setting

    check(set(found) == set(REQUIRED_SETTINGS), f"settings keys must be exactly {list(REQUIRED_SETTINGS)}")
    for key, (kind, default) in REQUIRED_SETTINGS.items():
        setting = found[key]
        check(setting.get("type") == kind, f"setting {key}: type must be {kind}")
        check(setting.get("default") == default
              and type(setting.get("default")) is type(default),
              f"setting {key}: default must be {default!r}")
        if key == "forwardMode":
            option_values = [opt["value"] for opt in setting.get("options", [])]
            check(option_values == ["otp_only", "all_notifications"],
                  "forwardMode options must be ['otp_only', 'all_notifications']")
        if key == "displaySeconds":
            check(setting.get("min") == 10 and setting.get("max") == 180,
                  "displaySeconds range must be 10-180")
        if key == "deviceAddress":
            check(setting.get("maxLength") == 32, "deviceAddress maxLength must be 32")

    print(
        f"manifest OK: {plugin_id} v{version}; api=3; permissions={permissions}; "
        f"settings={list(found)}"
    )


def main() -> int:
    if len(sys.argv) != 2:
        print(f"usage: {Path(sys.argv[0]).name} <plugin.json>", file=sys.stderr)
        return 2
    validate(Path(sys.argv[1]))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
