"""Run a local, temporary TEI-compatible small reranker for nest eval."""
import argparse
from http.server import HTTPServer, BaseHTTPRequestHandler
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread

from compare_mldr import load_scorer, SMALL_WEIGHTS


def evaluate(args):
    score = load_scorer(args.small, SMALL_WEIGHTS)
    score("検索", ["検索文書"])

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            if self.path != "/rerank":
                self.send_error(404)
                return
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            scores = score(request["query"], request["texts"])
            raw = json.dumps([dict(index=i, score=v) for i, v in enumerate(scores)]).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    with HTTPServer(("127.0.0.1", 0), Handler) as server, TemporaryDirectory() as tmp:
        config = args.config.read_text("utf8")
        marker = "    - use: context.assemble"
        if config.count(marker) != 1:
            raise ValueError("Expected one context.assemble in module-list YAML")
        path = Path(tmp) / "eval.yaml"
        path.write_text(config.replace(marker, f"""    - use: rerank.cross_encoder
      with:
        url: http://127.0.0.1:{server.server_port}/rerank
        format: tei
        candidates: 20
        max_chars: 180
        match_window: true
        original_percent: {args.percent}
{marker}"""), encoding="utf8")
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            subprocess.run(["node", "tools/rag/cli.mjs", "eval", "--project", args.project,
                            "--config", path, "--split", args.split, "--json"], check=True)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("project", "config", "small"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--split", choices=["dev", "test"], default="dev")
    parser.add_argument("--percent", type=int, default=50)
    evaluate(parser.parse_args())
