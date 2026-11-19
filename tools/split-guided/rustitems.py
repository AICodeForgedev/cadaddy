"""Top-level item segmenter for one Rust source file (no dependencies).

Cuts a file into its top-level items, each with the comments and blank lines in front of it,
so the pieces join back to the exact original text. Used by split_guided.py.
"""

import bisect
import re

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


class Tok:
    __slots__ = ("kind", "text", "start", "end")

    def __init__(self, kind, text, start, end):
        self.kind, self.text, self.start, self.end = kind, text, start, end

    def __repr__(self):
        return f"Tok({self.kind},{self.text!r},{self.start})"


def lex(src):
    """Tokens of `src`: ident, punct, lit (strings/chars/numbers), lifetime, comment."""
    toks = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c in " \t\r\n":
            i += 1
            continue
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            toks.append(Tok("comment", src[i:j], i, j))
            i = j
            continue
        if src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            toks.append(Tok("comment", src[i:j], i, j))
            i = j
            continue
        m = re.compile(r'(?:br|r|cr)(#*)"').match(src, i)
        if m:
            hashes = m.group(1)
            end = src.find('"' + hashes, m.end())
            j = n if end < 0 else end + 1 + len(hashes)
            toks.append(Tok("lit", src[i:j], i, j))
            i = j
            continue
        if c == '"' or (c in "bc" and i + 1 < n and src[i + 1] == '"'):
            j = i + (2 if c != '"' else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j += 1
            toks.append(Tok("lit", src[i:j], i, j))
            i = j
            continue
        if c == "'" or (c == "b" and i + 1 < n and src[i + 1] == "'"):
            k = i + (1 if c == "'" else 2)
            if k < n and src[k] == "\\":
                j = k + 2  # past the backslash and the escaped character
                while j < n and src[j] != "'":
                    j += 1
                j += 1
                toks.append(Tok("lit", src[i:j], i, j))
                i = j
                continue
            if k + 1 < n and src[k + 1] == "'":
                toks.append(Tok("lit", src[i : k + 2], i, k + 2))
                i = k + 2
                continue
            if c == "'":
                m = IDENT.match(src, k)
                j = m.end() if m else k
                toks.append(Tok("lifetime", src[i:j], i, j))
                i = j
                continue
        m = IDENT.match(src, i)
        if m:
            if m.group(0) == "r" and src.startswith("r#", i):  # raw identifier
                m2 = IDENT.match(src, i + 2)
                toks.append(Tok("ident", src[i : m2.end()], i, m2.end()))
                i = m2.end()
                continue
            toks.append(Tok("ident", m.group(0), i, m.end()))
            i = m.end()
            continue
        if c.isdigit():
            m = re.compile(r"[0-9][0-9_]*(?:\.[0-9][0-9_]*)?(?:[eE][+-]?[0-9_]+)?[A-Za-z0-9_]*").match(src, i)
            j = m.end()
            # `1..2` must not eat the dot; the regex needs a digit after '.', so it doesn't.
            toks.append(Tok("lit", src[i:j], i, j))
            i = j
            continue
        if src.startswith("::", i) or src.startswith("->", i) or src.startswith("=>", i):
            toks.append(Tok("punct", src[i : i + 2], i, i + 2))
            i += 2
            continue
        toks.append(Tok("punct", c, i, i + 1))
        i += 1
    return TokList(toks)


class TokList(list):
    """A token list that can carry its start offsets (for `between`)."""


OPEN, CLOSE = "([{", ")]}"


class Item:
    """One top-level item: `text` is its leading trivia (comments, blank lines) plus the item."""

    def __init__(self, start, item_start, end, toks):
        self.start, self.item_start, self.end, self.toks = start, item_start, end, toks
        self.kind, self.name, self.vis = classify(toks)
        attrs = "".join(t.text for t in attr_tokens(toks))
        self.cfg_test = "#[cfg(test)]" in attrs
        self.is_test_fn = self.kind == "fn" and any(
            a == "test" for a in attr_names(toks)
        )

    def __repr__(self):
        return f"Item({self.kind} {self.name} @{self.start})"


def attr_tokens(toks):
    out, i = [], 0
    while i < len(toks) and toks[i].text == "#":
        j = skip_group(toks, i + 1 if toks[i + 1].text == "[" else i + 2)
        out.extend(toks[i:j])
        i = j
    return out


def attr_names(toks):
    names, i = [], 0
    while i < len(toks) and toks[i].text == "#":
        k = i + 1 if toks[i + 1].text == "[" else i + 2
        names.append(toks[k + 1].text)
        i = skip_group(toks, k)
    return names


def skip_group(toks, i):
    """`toks[i]` opens a group; index just past its close."""
    depth = 0
    while i < len(toks):
        t = toks[i].text
        if toks[i].kind == "punct" and t in OPEN:
            depth += 1
        elif toks[i].kind == "punct" and t in CLOSE:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return i


def header(toks):
    """Index of the first token after the attributes."""
    i = 0
    while i < len(toks) and toks[i].text == "#":
        i = skip_group(toks, i + 1 if toks[i + 1].text == "[" else i + 2)
    return i


def vis_span(toks, i):
    """(start, end) token span of a visibility at `i` (end == start when none)."""
    if i < len(toks) and toks[i].text == "pub":
        if i + 1 < len(toks) and toks[i + 1].text == "(":
            inner = toks[i + 2].text
            if inner in ("crate", "super", "self", "in"):
                return i, skip_group(toks, i + 1)
        return i, i + 1
    return i, i


def classify(toks):
    i = header(toks)
    vs, ve = vis_span(toks, i)
    vis = " ".join(t.text for t in toks[vs:ve]).replace("( ", "(").replace(" )", ")")
    i = ve
    quals = {"const", "async", "unsafe", "extern", "default"}
    while i < len(toks) and (toks[i].text in quals or toks[i].kind == "lit"):
        if toks[i].text == "const" and toks[i + 1].kind == "ident" and toks[i + 1].text not in (
            "fn", "async", "unsafe", "extern"
        ):
            return "const", toks[i + 1].text, vis
        i += 1
    kw = toks[i].text
    if kw == "fn":
        return "fn", toks[i + 1].text, vis
    if kw in ("struct", "enum", "union", "trait", "type", "static", "mod"):
        j = i + 1
        if kw == "static" and toks[j].text == "mut":
            j += 1
        return kw, toks[j].text, vis
    if kw == "impl":
        return "impl", impl_name(toks, i), vis
    if kw == "use":
        return "use", " ".join(t.text for t in toks[i + 1 :]), vis
    if kw == "macro_rules":
        return "macro", toks[i + 2].text, vis
    if toks[i + 1].text == "!":
        return "macro_call", kw, vis
    return "other", kw, vis


def impl_name(toks, i):
    """`impl<T> Trait for Type<T>` -> 'Trait for Type'; `impl Type` -> 'Type'."""
    j = i + 1
    if toks[j].text == "<":
        depth = 0
        while True:
            if toks[j].text == "<":
                depth += 1
            elif toks[j].text == ">":
                depth -= 1
                if depth == 0:
                    j += 1
                    break
            j += 1
    words, depth = [], 0
    while j < len(toks) and not (toks[j].text in ("{", "where") and depth == 0):
        t = toks[j].text
        if t == "<":
            depth += 1
        elif t == ">":
            depth -= 1
        elif depth == 0 and toks[j].kind == "ident":
            words.append(t)
        j += 1
    return " ".join(words)


def items(src, toks=None):
    """Top-level items of `src`. The file's leading inner doc (`//!` and `#![..]`) is item 0 of
    kind 'preamble'; trailing trivia is the last item of kind 'tail'."""
    toks = lex(src) if toks is None else toks
    out = []
    code = [t for t in toks if t.kind != "comment"]
    i = 0
    # Preamble: inner attributes and the comments before the first real item.
    while i < len(code) and code[i].text == "#" and code[i + 1].text == "!":
        i = skip_group(code, i + 2)
    prev_end = 0
    if i > 0:
        prev_end = code[i - 1].end
    pre = Item.__new__(Item)
    pre.kind, pre.name, pre.vis, pre.cfg_test, pre.is_test_fn = "preamble", "", "", False, False
    # Leading `//!` comments belong to the preamble.
    for t in toks:
        if t.kind == "comment" and t.start >= prev_end and t.text.startswith("//!"):
            prev_end = t.end
        elif t.start >= prev_end:
            break
    pre.start, pre.item_start, pre.end, pre.toks = 0, 0, prev_end, []
    out.append(pre)
    while i < len(code):
        start = i
        depth = 0
        while i < len(code):
            t = code[i]
            if t.kind == "punct" and t.text in OPEN:
                depth += 1
            elif t.kind == "punct" and t.text in CLOSE:
                depth -= 1
                if depth == 0 and t.text == "}":
                    i += 1
                    if i < len(code) and code[i].text == ";":
                        i += 1
                    elif _needs_semicolon(code[start:i]):
                        continue
                    break
            elif depth == 0 and t.text == ";":
                i += 1
                break
            i += 1
        it_toks = code[start:i]
        it = Item(prev_end, it_toks[0].start, it_toks[-1].end, it_toks)
        out.append(it)
        prev_end = it.end
    tail = Item.__new__(Item)
    tail.kind, tail.name, tail.vis, tail.cfg_test, tail.is_test_fn = "tail", "", "", False, False
    tail.start, tail.item_start, tail.end, tail.toks = prev_end, len(src), len(src), []
    out.append(tail)
    return out


def _needs_semicolon(toks):
    """An item whose `}` does not end it: `const X: T = S { .. }.method();` style. We stop at a
    depth-0 `}` only for items that end with a block; const/static/type/use end with `;`."""
    i = header(toks)
    _, i = vis_span(toks, i)
    return i < len(toks) and toks[i].text in ("const", "static", "use", "type") and not (
        toks[i].text == "const" and toks[i + 1].text in ("fn", "async", "unsafe")
    )


def text_of(src, it):
    return src[it.start : it.end]


def between(toks, a, b):
    """Tokens starting in [a, b) (`toks` in source order)."""
    starts = getattr(toks, "_starts", None)
    if starts is None:
        starts = [t.start for t in toks]
        try:
            toks._starts = starts
        except AttributeError:
            pass
    return toks[bisect.bisect_left(starts, a) : bisect.bisect_left(starts, b)]
