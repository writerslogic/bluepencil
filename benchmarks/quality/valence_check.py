"""Compare `profile` valence with the reference vaderSentiment 3.3.2 on sentences of six novels.

    uv run --no-project --with vaderSentiment==3.3.2 python -I benchmarks/quality/valence_check.py target/release/bluepencil target/fiction

The reference reads the same text with curly quotes made straight and dashes made spaces, as the
port does, so the differences left come from stripping punctuation from short words.
"""
import json, subprocess, sys, random, statistics
from vaderSentiment.vaderSentiment import SentimentIntensityAnalyzer
binary, folder = sys.argv[1], sys.argv[2]
books = ["1342", "84", "64317", "2701", "345", "1260"]
a = SentimentIntensityAnalyzer()
rows = []
def norm(t):
    for x, y in (("‘", "'"), ("’", "'"), ("“", '"'), ("”", '"'), ("—", " "), ("–", " "), ("--", " ")):
        t = t.replace(x, y)
    return t
for b in books:
    src = open(f"{folder}/{b}.txt", encoding="utf-8").read().encode()
    out = json.loads(subprocess.run([binary, "--json", "profile", "--by", "sentence", f"{folder}/{b}.txt"], capture_output=True, text=True, check=True).stdout)
    for p in out[0]["points"]:
        if p["totals"]["words"] < 3: continue
        text = src[p["span"]["start"]:p["span"]["end"]].decode()
        rows.append((p["values"]["valence"], a.polarity_scores(norm(text))["compound"]))
random.Random(1).shuffle(rows)
ours = [r[0] for r in rows]; ref = [r[1] for r in rows]
diff = sorted(abs(x - y) for x, y in rows)
sign = sum((x > 0.05) - (x < -0.05) == (y > 0.05) - (y < -0.05) for x, y in rows) / len(rows)
print(f"{len(rows)} sentences: correlation {statistics.correlation(ours, ref):.4f}, exact (<0.0005) {sum(d < 5e-4 for d in diff)/len(diff):.1%}, "
      f"median abs diff {diff[len(diff)//2]:.4f}, 95th {diff[int(len(diff)*.95)]:.4f}, same class (±0.05) {sign:.1%}")
