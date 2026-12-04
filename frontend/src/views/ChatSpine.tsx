import { useEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { Paperclip, Pencil, Send, Square, X } from "lucide-react";
import { openThing } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
} from "@/components/ui/input-group";
import { ScrollProgress } from "@/components/ui/scroll-progress";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { Pill, PillButton } from "@/components/kibo-ui/pill";
import { WorkingThoughtStrip } from "@/cards/WorkingThoughtStrip";
import { UiCardRenderer } from "@/cards/UiCardRenderer";
import { McpAppFrame } from "@/cards/McpAppFrame";
import { ErgonMark } from "@/shell/ErgonLogo";
import { VoiceDrawer } from "@/shell/VoiceDrawer";
import { announce } from "@/lib/announce";
import {
  scrubUserText,
  type AgentIdentity,
  type ChatMessageEntry,
  type ThoughtStep,
  type UiCardActionPayload,
} from "@/lib/v050";
import { cn } from "@/lib/utils";

const STARTER_PROMPTS = [
  {
    title: "Summarize notes to Word",
    detail: "Turns workspace notes into a formatted .docx brief.",
    prompt: "Tidy my notes into an executive summary and export as Word",
  },
  {
    title: "Reconcile CSV to Excel",
    detail: "Audits line-item totals and exports a verified .xlsx sheet.",
    prompt: "Reconcile workspace expenses into a clean Excel workbook",
  },
  {
    title: "Audit contract clauses",
    detail: "Flags risks, missing terms, and action owners with citations.",
    prompt: "Audit my workspace contracts for risks and missing clauses",
  },
];

export function ChatSpine({
  threadId,
  identity,
  messages,
  draft,
  setDraft,
  attachments,
  onRemoveAttachment,
  busy,
  runStartedMs,
  thoughts,
  onSend,
  onCancel,
  onUploadFiles,
  onCardAction,
  onOpenLiveView,
  onVoiceTranscript,
}: {
  threadId: string;
  identity: AgentIdentity;
  messages: ChatMessageEntry[];
  draft: string;
  setDraft: (val: string) => void;
  attachments: string[];
  onRemoveAttachment: (path: string) => void;
  busy: boolean;
  runStartedMs: number;
  thoughts: ThoughtStep[];
  onSend: () => Promise<void>;
  onCancel: () => Promise<void>;
  onUploadFiles: (files: FileList | File[]) => Promise<number>;
  onCardAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
  onOpenLiveView: (swarmId: string) => void;
  onVoiceTranscript: () => void;
}) {
  const agentName = identity.name?.trim() || "Companion";
  const scrollRef = useRef<HTMLDivElement>(null);
  const targetRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const initialScrolledRef = useRef(false);
  const [attachHint, setAttachHint] = useState(false);

  // Progressive fallback for browsers without CSS scroll-initial-target
  useEffect(() => {
    if (initialScrolledRef.current) return;
    if (messages.length === 0) return;
    initialScrolledRef.current = true;
    const supportsCss =
      typeof CSS !== "undefined" &&
      typeof CSS.supports === "function" &&
      CSS.supports("scroll-initial-target", "nearest");
    if (!supportsCss) {
      targetRef.current?.scrollIntoView({ behavior: "instant", block: "end" });
    }
  }, [messages.length]);

  useEffect(() => {
    if (busy) {
      targetRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [busy, thoughts.length]);

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (e.nativeEvent.isComposing || e.keyCode === 229) {
        return;
      }
      if (!busy && draft.trim()) {
        void onSend();
      }
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    setAttachHint(false);
    if (e.target.files && e.target.files.length > 0) {
      void onUploadFiles(e.target.files);
      e.target.value = "";
    }
  };

  return (
    <section
      id="chat-spine-view"
      aria-label="Main agent conversation"
      className="relative flex min-h-0 w-full min-w-0 max-w-full flex-1 flex-col overflow-x-hidden bg-canvas"
      data-answers="1"
    >
      <div
        ref={scrollRef}
        className="relative min-h-0 w-full min-w-0 flex-1 overflow-y-auto overflow-x-hidden px-3 pt-5 pb-8 sm:px-6 sm:pt-6"
      >
        {messages.length > 3 && (
          <ScrollProgress
            containerRef={scrollRef}
            className="sticky top-0 z-20 h-0.5 bg-blue"
          />
        )}

        <div className="mx-auto flex w-full min-w-0 max-w-[760px] flex-col gap-5">
          {messages.length === 0 && !busy ? (
            <div className="flex w-full min-w-0 flex-col items-start gap-4 pt-8 pb-6 sm:pt-12">
              <div className="flex items-center gap-2.5 text-ink">
                <ErgonMark className="size-6 shrink-0" />
                <h1 className="text-title font-medium text-ink">
                  What would you like {agentName} to finish?
                </h1>
              </div>
              <p className="max-w-lg text-sm text-ink-2">
                {identity.greeting ||
                  "Ask for research, documents, spreadsheets, or multi-step tasks. Approvals, app sign-ins, and live progress appear directly in this thread."}
              </p>
              <div className="flex flex-wrap items-center gap-1.5">
                {identity.tagline && (
                  <Pill className="h-6 px-2.5 text-xs text-ink-2">{identity.tagline}</Pill>
                )}
                {identity.traits.slice(0, 3).map((t) => (
                  <Pill key={t} className="h-6 px-2 text-xs text-ink-2">
                    {t}
                  </Pill>
                ))}
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => openThing("identity")}
                  className="h-6 gap-1 px-2 text-xs text-ink-2 hover:text-ink"
                >
                  <Pencil className="size-3" strokeWidth={1.5} aria-hidden="true" />
                  Name or customize
                </Button>
              </div>
              <div className="grid w-full min-w-0 gap-2 sm:grid-cols-3">
                {STARTER_PROMPTS.map((item) => (
                  <Button
                    key={item.title}
                    variant="outline"
                    className="h-auto sm:h-auto w-full min-w-0 flex-col items-start justify-start gap-1 p-3 text-left whitespace-normal"
                    onClick={() => {
                      setDraft(item.prompt);
                      announce(`Filled task prompt: ${item.title}`);
                      textareaRef.current?.focus();
                    }}
                  >
                    <span className="text-sm font-medium text-ink">{item.title}</span>
                    <span className="text-xs font-normal text-ink-2">{item.detail}</span>
                  </Button>
                ))}
              </div>
            </div>
          ) : (
            <>
              {messages.map((msg) => {
                const isUser = msg.role === "user";
                return (
                  <article
                    key={msg.id}
                    className={cn(
                      "flex w-full min-w-0 max-w-full flex-col gap-2.5",
                      isUser ? "items-end" : "items-start"
                    )}
                  >
                    {msg.content && (
                      <div
                        className={cn(
                          "min-w-0 max-w-full text-sm leading-6 whitespace-pre-wrap break-words [overflow-wrap:anywhere]",
                          isUser
                            ? "max-w-[85%] rounded-panel border border-hairline bg-board px-4 py-2.5 text-ink"
                            : "w-full text-ink"
                        )}
                      >
                        {scrubUserText(msg.content)}
                      </div>
                    )}

                    {msg.thoughts && msg.thoughts.length > 0 && (
                      <div className="w-full min-w-0 max-w-full">
                        <WorkingThoughtStrip
                          thoughts={msg.thoughts}
                          busy={false}
                          startedMs={0}
                        />
                      </div>
                    )}

                    {msg.cards && msg.cards.length > 0 && (
                      <div className="flex w-full min-w-0 max-w-full flex-col gap-3">
                        {msg.cards.map((card) => (
                          <UiCardRenderer
                            key={card.id}
                            card={card}
                            onAction={onCardAction}
                            onOpenFile={(path) => openThing(`file:${path}`)}
                            onOpenLiveView={onOpenLiveView}
                          />
                        ))}
                      </div>
                    )}

                    {msg.mcp_app_url && (
                      <div className="w-full min-w-0 max-w-full">
                        <McpAppFrame url={msg.mcp_app_url} />
                      </div>
                    )}
                  </article>
                );
              })}

              {(busy || thoughts.length > 0) && (
                <div className="w-full min-w-0 max-w-full" data-answers="2">
                  <WorkingThoughtStrip
                    thoughts={thoughts}
                    busy={busy}
                    startedMs={runStartedMs}
                  />
                </div>
              )}
            </>
          )}

          <div ref={targetRef} tabIndex={-1} className="chat-scroll-target h-px w-full" />
        </div>
      </div>

      {/* Single floating COSS InputGroup composer */}
      <div className="w-full min-w-0 shrink-0 px-3 pt-2 pb-4 sm:px-6 sm:pb-5">
        <div className="mx-auto w-full min-w-0 max-w-[760px]">
          {attachHint && attachments.length === 0 && (
            <p className="mb-1.5 px-1 text-xs text-ink-2">
              Select one or more files from your device to attach to this task.
            </p>
          )}
          {attachments.length > 0 && (
            <div className="mb-2 flex flex-wrap gap-1.5">
              {attachments.map((p) => (
                <Pill key={p} className="h-6 sm:h-6">
                  <span className="font-mono text-xs">{p}</span>
                  <PillButton
                    aria-label={`Remove ${p}`}
                    onClick={() => onRemoveAttachment(p)}
                  >
                    <X className="size-3" strokeWidth={1.5} aria-hidden="true" />
                  </PillButton>
                </Pill>
              ))}
            </div>
          )}

          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="sr-only"
            aria-label="Upload workspace files"
            onChange={handleFileChange}
          />

          <InputGroup className="box-border w-full min-w-0 max-w-full rounded-panel border border-hairline bg-surface p-1.5 shadow-card">
            <InputGroupTextarea
              ref={textareaRef}
              data-composer-input="1"
              aria-label={`Message ${agentName}`}
              placeholder={`Ask ${agentName} to research, draft, analyze, or coordinate a task…`}
              rows={2}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={handleKeyDown}
              className="min-h-[52px] resize-none border-0 bg-transparent px-3 py-2 text-sm text-ink shadow-none focus-visible:ring-0"
            />
            <InputGroupAddon align="block-end" className="justify-between px-1.5 pb-1">
              <div className="flex items-center gap-1">
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Attach files"
                        onClick={() => {
                          setAttachHint(true);
                          announce("Choose files from your device to attach");
                          fileInputRef.current?.click();
                        }}
                      >
                        <Paperclip className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                      </Button>
                    }
                  />
                  <TooltipContent>Attach files</TooltipContent>
                </Tooltip>

                <VoiceDrawer
                  threadId={threadId}
                  agentName={agentName}
                  onTranscriptSent={() => onVoiceTranscript()}
                />
              </div>

              {busy ? (
                <Button variant="outline" size="sm" onClick={() => void onCancel()}>
                  <Square className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Stop
                </Button>
              ) : (
                <Button
                  variant="default"
                  size="sm"
                  disabled={!draft.trim()}
                  onClick={() => void onSend()}
                >
                  <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Send task
                </Button>
              )}
            </InputGroupAddon>
          </InputGroup>
        </div>
      </div>
    </section>
  );
}
