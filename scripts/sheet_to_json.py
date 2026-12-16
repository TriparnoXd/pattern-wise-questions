#!/usr/bin/env python3
"""Convert the "DSA patterns Cheat Sheet" Google Sheet into data/questions.json.

Usage:
    # 1. In Google Sheets: File > Download > Comma-separated values (.csv)
    # 2. Run:
    python3 scripts/sheet_to_json.py sheet.csv > data/questions.json

The sheet layout this expects (Sheet1):
    column A  optional sub-group label (e.g. "Traversal", "2 heaps")
    column B  pattern header ("1. Pattern: Two Pointers") or question title
    column C-E links (non-URL cells such as "Homework" become a note)

A row with links but no title adds its links to the question above it.
The script also accepts a JSON array of rows (the same columns) instead of CSV.
"""
import csv
import json
import re
import sys
from urllib.parse import urlparse

SOURCE = "https://docs.google.com/spreadsheets/d/1T5-nGsJ9WNwna44e9WWRD0jlZIT5KxVOGvylcvvVrY8"

HEADER_RE = re.compile(r"pattern|^(graphs?|dp\b|greedy)\b", re.I)
DIFF_RE = re.compile(r"\(\s*(easy|med|medium|hard)\s*\)", re.I)


def slug(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


def clean_pattern(name: str) -> str:
    name = name.strip()
    name = re.sub(r"^\d+\.\s*", "", name)
    name = re.sub(r"^pattern\s*:\s*", "", name, flags=re.I)
    name = re.sub(r"\s+pattern$", "", name, flags=re.I)
    if name.isupper():
        name = name.title()
    return name.strip()


def link_label(url: str) -> str:
    host = urlparse(url).netloc.lower().removeprefix("www.")
    if "leetcode" in host:
        return "LeetCode"
    if "geeksforgeeks" in host:
        return "GFG"
    if "youtube" in host or "youtu.be" in host:
        return "Video"
    return host


def load_rows(path: str):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    if path.endswith(".json"):
        return json.loads(text)
    return list(csv.reader(text.splitlines()))


def convert(rows):
    patterns = []
    seen_ids = set()
    current = None
    subgroup = None
    last_q = None
    for row in rows:
        row = [(c or "").strip() for c in row] + [""] * 5
        group, title, cells = row[0], row[1], [c for c in row[2:] if c]
        if title.lower() == "question" or (not title and not cells):
            continue
        links = [c for c in cells if c.startswith("http")]
        notes = [c for c in cells if not c.startswith("http")]

        if title and not links and HEADER_RE.search(title):
            name = clean_pattern(title)
            current = {"id": slug(name), "name": name, "questions": []}
            patterns.append(current)
            subgroup, last_q = None, None
            continue
        if current is None:
            continue  # title rows above the first pattern
        if not title:
            if last_q is not None:
                last_q["links"] += [{"label": link_label(u), "url": u} for u in links]
            continue
        if group:
            subgroup = group

        difficulty = None
        m = DIFF_RE.search(title)
        if m:
            d = m.group(1).lower()
            difficulty = "medium" if d.startswith("med") else d
            title = re.sub(r"\s{2,}", " ", DIFF_RE.sub("", title)).strip()

        qid = f"{current['id']}--{slug(title)}"
        base, n = qid, 2
        while qid in seen_ids:
            qid, n = f"{base}-{n}", n + 1
        seen_ids.add(qid)

        last_q = {
            "id": qid,
            "title": title,
            "difficulty": difficulty,
            "subgroup": subgroup,
            "links": [{"label": link_label(u), "url": u} for u in links],
            "note": ", ".join(notes) or None,
        }
        current["questions"].append(last_q)
    return {"source": SOURCE, "patterns": patterns}


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    json.dump(convert(load_rows(sys.argv[1])), sys.stdout, indent=2, ensure_ascii=False)
    sys.stdout.write("\n")
