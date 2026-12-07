# SPDX-License-Identifier: MIT OR Apache-2.0
#!/usr/bin/env python3
"""Small fail-closed SPDX expression parser for the ZyrOS dependency policy."""

from __future__ import annotations

import re
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
TOKEN_RE = re.compile(r"\s*(\(|\)|AND\b|OR\b|WITH\b|[A-Za-z0-9][A-Za-z0-9.+-]*)")


def load_policy(path: Path = ROOT / "license-policy.toml") -> tuple[set[str], set[str]]:
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    policy = data["policy"]
    return set(policy["allowed"]), set(policy.get("allowed_exceptions", []))


class SPDXParseError(ValueError):
    pass


class _Parser:
    def __init__(self, expression: str) -> None:
        expression = expression.strip()
        self.tokens: list[str] = []
        position = 0
        while position < len(expression):
            match = TOKEN_RE.match(expression, position)
            if not match:
                raise SPDXParseError(f"invalid SPDX token at offset {position}")
            self.tokens.append(match.group(1))
            position = match.end()
        self.index = 0

    def peek(self) -> str | None:
        return self.tokens[self.index] if self.index < len(self.tokens) else None

    def take(self) -> str:
        token = self.peek()
        if token is None:
            raise SPDXParseError("unexpected end of SPDX expression")
        self.index += 1
        return token

    def parse(self) -> Any:
        if not self.tokens:
            raise SPDXParseError("empty SPDX expression")
        result = self.parse_or()
        if self.peek() is not None:
            raise SPDXParseError(f"unexpected token {self.peek()!r}")
        return result

    def parse_or(self) -> Any:
        items = [self.parse_and()]
        while self.peek() == "OR":
            self.take()
            items.append(self.parse_and())
        return items[0] if len(items) == 1 else ("OR", *items)

    def parse_and(self) -> Any:
        items = [self.parse_with()]
        while self.peek() == "AND":
            self.take()
            items.append(self.parse_with())
        return items[0] if len(items) == 1 else ("AND", *items)

    def parse_with(self) -> Any:
        item = self.parse_primary()
        if self.peek() == "WITH":
            self.take()
            exception = self.take()
            if exception in {"AND", "OR", "WITH", "(", ")"}:
                raise SPDXParseError("invalid SPDX exception identifier")
            item = ("WITH", item, exception)
        return item

    def parse_primary(self) -> Any:
        token = self.take()
        if token == "(":
            item = self.parse_or()
            if self.take() != ")":
                raise SPDXParseError("missing closing parenthesis")
            return item
        if token in {")", "AND", "OR", "WITH"}:
            raise SPDXParseError(f"unexpected operator {token!r}")
        return ("LICENSE", token)


def parse_spdx(expression: str) -> Any:
    return _Parser(expression).parse()



def load_legacy_license_overrides(
    path: Path = ROOT / "license-policy.toml",
) -> dict[tuple[str, str, str, str, str], dict[str, Any]]:
    """Load package-specific legacy Cargo declaration reviews.

    Keys bind the exact crate identity, registry source, original declaration,
    and Cargo.lock archive checksum. No global slash-to-OR normalization occurs.
    """
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    result: dict[tuple[str, str, str, str, str], dict[str, Any]] = {}
    for entry in data.get("legacy_license_overrides", []):
        key = (
            entry["name"],
            entry["version"],
            entry["source"],
            entry["declared"],
            entry["checksum"],
        )
        if key in result:
            raise ValueError(f"duplicate legacy license override for {key!r}")
        result[key] = entry
    return result


def resolve_package_license(
    package: dict[str, Any],
    lock_checksum: str | None,
    path: Path = ROOT / "license-policy.toml",
) -> tuple[str | None, dict[str, Any] | None]:
    """Resolve one Cargo package license, using only exact reviewed exceptions.

    A valid SPDX expression is always evaluated as declared. A legacy override
    is considered only when the upstream declaration is not parseable SPDX and
    every package/registry/version/declaration/checksum field matches exactly.
    """
    declared = package.get("license")
    if not declared:
        return None, None

    try:
        parse_spdx(declared)
    except SPDXParseError:
        if not lock_checksum:
            return declared, None
        key = (
            package.get("name", ""),
            package.get("version", ""),
            package.get("source") or "",
            declared,
            lock_checksum,
        )
        override = load_legacy_license_overrides(path).get(key)
        if override is None:
            return declared, None
        normalized = override["normalized_spdx"]
        try:
            parse_spdx(normalized)
        except SPDXParseError:
            return declared, None
        return normalized, override

    return declared, None

def expression_is_allowed(
    expression: str,
    allowed: set[str] | None = None,
    allowed_exceptions: set[str] | None = None,
) -> bool:
    if allowed is None or allowed_exceptions is None:
        policy_allowed, policy_exceptions = load_policy()
        allowed = policy_allowed if allowed is None else allowed
        allowed_exceptions = policy_exceptions if allowed_exceptions is None else allowed_exceptions
    try:
        tree = parse_spdx(expression)
    except SPDXParseError:
        return False

    def evaluate(node: Any) -> bool:
        if node[0] == "LICENSE":
            return node[1] in allowed
        if node[0] == "WITH":
            return evaluate(node[1]) and node[2] in allowed_exceptions
        if node[0] == "AND":
            return all(evaluate(child) for child in node[1:])
        if node[0] == "OR":
            return any(evaluate(child) for child in node[1:])
        return False

    return evaluate(tree)
