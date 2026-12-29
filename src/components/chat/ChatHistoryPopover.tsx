import { useState } from "react";
import { Check, MessageSquare, Pencil, Plus, Search, Trash2, X } from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { ChatSession } from "../../types/agent";

interface ChatHistoryPopoverProps {
  open: boolean;
  sessions: ChatSession[];
  activeSessionId: string | null;
  onClose: () => void;
  onSelectSession: (id: string) => void;
  onNewSession: () => void;
  onRenameSession: (id: string, title: string) => void;
  onDeleteSession: (id: string) => void;
}

export function ChatHistoryPopover({
  open,
  sessions,
  activeSessionId,
  onClose,
  onSelectSession,
  onNewSession,
  onRenameSession,
  onDeleteSession,
}: ChatHistoryPopoverProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftTitle, setDraftTitle] = useState("");

  if (!open) return null;

  const q = query.trim().toLowerCase();
  const filtered = q
    ? sessions.filter(
        (s) =>
          s.title.toLowerCase().includes(q) || s.lastPreview.toLowerCase().includes(q),
      )
    : sessions;

  return (
    <div className="aegis-sticky-glass absolute left-0 top-full z-40 mt-2 w-80 overflow-hidden rounded-2xl shadow-2xl">
      <div className="flex items-center justify-between border-b border-zinc-500/15 px-3 py-2.5">
        <span className="aegis-text-primary text-xs font-bold">{t.chat.historyTitle}</span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => {
              onNewSession();
              onClose();
            }}
            className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-2.5 py-1 text-[10.5px] font-semibold text-white hover:bg-zinc-800"
          >
            <Plus className="h-3 w-3" />
            {t.chat.newChat}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="aegis-text-muted rounded-full p-1 hover:bg-zinc-500/12"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div className="border-b border-zinc-500/12 px-3 py-2">
        <div className="aegis-subtle-surface flex items-center gap-2 rounded-xl px-2.5 py-1.5">
          <Search className="aegis-text-muted h-3.5 w-3.5 shrink-0" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t.chat.searchHistory}
            className="aegis-text-primary w-full bg-transparent text-xs outline-none placeholder:text-zinc-400"
          />
        </div>
      </div>

      <div className="aegis-scroll max-h-72 space-y-1 overflow-y-auto p-2">
        {filtered.length === 0 ? (
          <p className="aegis-text-muted py-6 text-center text-[11px]">{t.chat.noHistory}</p>
        ) : (
          filtered.map((s) => {
            const active = s.id === activeSessionId;
            const isEditing = editingId === s.id;
            return (
              <div
                key={s.id}
                className={`group flex items-center gap-2 rounded-xl px-2.5 py-2 transition ${
                  active ? "bg-[#141416] text-white" : "hover:bg-zinc-500/10"
                }`}
              >
                <MessageSquare
                  className={`h-3.5 w-3.5 shrink-0 ${active ? "text-zinc-300" : "aegis-text-muted"}`}
                />
                {isEditing ? (
                  <div className="flex min-w-0 flex-1 items-center gap-1">
                    <input
                      type="text"
                      value={draftTitle}
                      onChange={(e) => setDraftTitle(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && draftTitle.trim()) {
                          onRenameSession(s.id, draftTitle.trim());
                          setEditingId(null);
                        } else if (e.key === "Escape") {
                          setEditingId(null);
                        }
                      }}
                      autoFocus
                      className="min-w-0 flex-1 rounded bg-white/15 px-1.5 py-0.5 text-xs outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => {
                        if (draftTitle.trim()) onRenameSession(s.id, draftTitle.trim());
                        setEditingId(null);
                      }}
                      className="rounded p-1 hover:bg-white/15"
                    >
                      <Check className="h-3 w-3 text-emerald-400" />
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      onSelectSession(s.id);
                      onClose();
                    }}
                    className="min-w-0 flex-1 text-left"
                  >
                    <p
                      className={`truncate text-xs font-semibold ${
                        active ? "text-white" : "aegis-text-primary"
                      }`}
                    >
                      {s.title}
                    </p>
                    <p
                      className={`truncate text-[10px] ${
                        active ? "text-zinc-300" : "aegis-text-muted"
                      }`}
                    >
                      {s.lastPreview || s.updatedAt}
                    </p>
                  </button>
                )}

                {!isEditing && (
                  <div className="flex shrink-0 items-center gap-0.5 opacity-0 transition group-hover:opacity-100">
                    <button
                      type="button"
                      title={t.chat.renameSession}
                      onClick={() => {
                        setEditingId(s.id);
                        setDraftTitle(s.title);
                      }}
                      className={`rounded p-1 ${
                        active ? "hover:bg-white/15" : "hover:bg-zinc-500/15"
                      }`}
                    >
                      <Pencil className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      title={t.common.delete}
                      onClick={() => onDeleteSession(s.id)}
                      className="rounded p-1 text-rose-400 hover:bg-rose-500/20"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
