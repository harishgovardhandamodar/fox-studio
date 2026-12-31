import { useEffect, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { BookOpen } from "lucide-react";
import { API_BASE } from "../api";

interface PageLink { title: string; file: string }

async function fetchText(path: string): Promise<string> {
  const tok = localStorage.getItem("fox.token");
  const r = await fetch(`${API_BASE}${path}`, {
    headers: tok ? { Authorization: `Bearer ${tok}` } : {},
  });
  if (!r.ok) throw new Error(`${r.status} ${path}`);
  return r.text();
}

/** 📖 Help — the GitBook manual (docs/gitbook/) rendered in-app.
 *  Pages + illustrations are served by fox-agentd (/api/docs/*);
 *  internal .md links navigate without leaving the app. */
export default function HelpView() {
  const [pages, setPages] = useState<PageLink[]>([]);
  const [page, setPage] = useState("README.md");
  const [content, setContent] = useState("");
  const [err, setErr] = useState("");
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let alive = true;
    fetchText("/api/docs/SUMMARY.md")
      .then((md) => {
        if (!alive) return;
        const links: PageLink[] = [];
        for (const m of md.matchAll(/\[([^\]]+)\]\(([^)]+\.md)\)/g)) links.push({ title: m[1], file: m[2] });
        if (links.length) setPages(links);
      })
      .catch(() => { if (alive) setPages([{ title: "Welcome", file: "README.md" }]); });
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setErr("");
    fetchText(`/api/docs/${page}`)
      .then((t) => { if (alive) setContent(t); })
      .catch((e) => {
        if (alive) {
          setErr(String(e));
          setContent("");
        }
      })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [page]);

  return (
    <div className="flex h-full min-h-0">
      <aside className="w-64 shrink-0 border-r border-fox-border bg-fox-surface p-3 overflow-y-auto space-y-0.5">
        <h3 className="font-semibold text-sm flex items-center gap-2 mb-2">
          <BookOpen size={15} className="text-fox-accent" /> Documentation
        </h3>
        {pages.map((p) => (
          <button key={p.file} onClick={() => setPage(p.file)}
            className={`w-full text-left text-sm rounded px-2 py-1.5 ${page === p.file ? "bg-fox-accent text-black font-semibold" : "hover:bg-fox-alt text-fox-text"}`}>
            {p.title}
          </button>
        ))}
        {pages.length === 0 && <p className="text-xs text-fox-faint">Loading contents…</p>}
        <p className="text-[11px] text-fox-faint pt-3">
          Rendered in-app from <span className="font-mono">docs/gitbook/</span> via fox-agentd
          (<span className="font-mono">/api/docs/*</span>). The same book syncs to GitBook.com.
        </p>
      </aside>
      <div className="flex-1 min-w-0 overflow-y-auto p-6">
        {loading && <p className="text-fox-faint text-sm">Loading…</p>}
        {err && (
          <p className="text-sm" style={{ color: "#ff5347" }}>
            Couldn’t load “{page}” — is fox-agentd (:5171) running? ({err})
          </p>
        )}
        {!err && !loading && (
          <div className="max-w-3xl space-y-3 [&_h1]:text-2xl [&_h1]:font-bold [&_h1]:mb-3 [&_h2]:text-xl [&_h2]:font-semibold [&_h2]:mt-6 [&_h2]:mb-2 [&_h3]:text-base [&_h3]:font-semibold [&_h3]:mt-5 [&_h3]:mb-1.5 [&_p]:text-sm [&_p]:leading-relaxed [&_p]:text-fox-text/90 [&_ul]:list-disc [&_ul]:pl-5 [&_ul]:space-y-1 [&_ol]:list-decimal [&_ol]:pl-5 [&_table]:text-sm [&_table]:border-collapse [&_th]:border [&_th]:border-fox-border [&_th]:px-2 [&_th]:py-1 [&_th]:bg-fox-alt [&_td]:border [&_td]:border-fox-border [&_td]:px-2 [&_td]:py-1 [&_blockquote]:border-l-2 [&_blockquote]:border-fox-accent [&_blockquote]:pl-3 [&_blockquote]:text-fox-muted [&_a]:text-fox-amber [&_a]:underline">
            <ReactMarkdown
              remarkPlugins={[remarkGfm]}
              components={{
                img: ({ src, alt }) => {
                  const s = String(src ?? "");
                  const url = s.startsWith("images/") ? `${API_BASE}/api/docs/images/${s.slice("images/".length)}` : s;
                  return <img src={url} alt={alt ?? ""} className="rounded-lg border border-fox-border max-w-full my-3" />;
                },
                a: ({ href, children }) => {
                  const h = String(href ?? "");
                  if (h.endsWith(".md")) {
                    const file = h.split("/").pop() ?? "README.md";
                    return (
                      <a href="#" onClick={(e) => { e.preventDefault(); setPage(file); }} className="text-fox-amber underline">
                        {children}
                      </a>
                    );
                  }
                  return <a href={h} target="_blank" rel="noreferrer">{children}</a>;
                },
                pre: ({ children }) => (
                  <pre className="bg-fox-alt border border-fox-border rounded-lg p-3 overflow-x-auto text-xs font-mono my-3">{children}</pre>
                ),
                code: ({ className, children }) => (
                  <code className={className ? className : "bg-fox-alt border border-fox-border rounded px-1 py-0.5 text-xs font-mono"}>{children}</code>
                ),
              }}
            >
              {content}
            </ReactMarkdown>
          </div>
        )}
      </div>
    </div>
  );
}
