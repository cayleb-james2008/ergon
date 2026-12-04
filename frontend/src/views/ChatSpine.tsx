import { useEffect, useRef, type ChangeEvent, type KeyboardEvent } from "react";
import { Paperclip, Send, Square, X } from "lucide-react";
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
import {
  scrubUserText,
  type ChatMessageEntry,
  type ThoughtStep,
  type UiCardActionPayload,
} from "@/lib/v050";
import { cn } from "@/lib/utils";

export function ChatSpine({
  threadId,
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
  const scrollRef = useRef<HTMLDivElement>(null);
  const targetRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const initialScrolledRef = useRef(false);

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
      if (!busy && draft.trim()) {
        void onSend();
      }
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    if (e.target.files && e.target.files.length > 0) {
      void onUploadFiles(e.target.files);
      e.target.value = "";
    }
  };

  return (
    <section
      id="chat-spine-view"
      aria-label="Main agent conversation"
      className="relative flex min-h-0 flex-1 flex-col bg-canvas"
      data-answers="1"
    >
      <div
        ref={scrollRef}
        className="relative min-h-0 flex-1 overflow-y-auto px-4 pt-6 pb-8"
      >
        {messages.length > 3 && (
          <ScrollProgress
            containerRef={scrollRef}
            className="sticky top-0 z-20 h-0.5 bg-blue"
          />
        )}

        <div className="mx-auto flex w-full max-w-[760px] flex-col gap-5">
          {messages.length === 0 && !busy ? (
            <div className="flex flex-col items-start gap-3 pt-12 pb-6">
              <div className="flex items-center gap-2.5 text-ink">
                <ErgonMark className="size-6" />
                <h1 className="text-title font-medium text-ink">
                  What would you like Ergon to finish?
                </h1>
              </div>
              <p className="max-w-lg text-sm text-ink-2">
                Ask for research, documents, spreadsheets, or multi-step tasks. Approvals, app sign-ins, and live progress appear directly in this thread.
              </p>
            </div>
          ) : (
            <>
              {messages.map((msg) => {
                const isUser = msg.role === "user";
                return (
                  <article
                    key={msg.id}
                    className={cn(
                      "flex flex-col gap-2.5",
                      isUser ? "items-end" : "items-start"
                    )}
                  >
                    {msg.content && (
                      <div
                        className={cn(
                          "max-w-full text-sm leading-6 whitespace-pre-wrap",
                          isUser
                            ? "max-w-[85%] rounded-panel bg-board px-4 py-2.5 text-ink border border-hairline"
                            : "w-full text-ink"
                        )}
                      >
                        {scrubUserText(msg.content)}
                      </div>
                    )}

                    {msg.thoughts && msg.thoughts.length > 0 && (
                      <div className="w-full">
                        <WorkingThoughtStrip
                          thoughts={msg.thoughts}
                          busy={false}
                          startedMs={0}
                        />
                      </div>
                    )}

                    {msg.cards && msg.cards.length > 0 && (
                      <div className="flex w-full flex-col gap-3">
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
                      <div className="w-full">
                        <McpAppFrame url={msg.mcp_app_url} />
                      </div>
                    )}
                  </article>
                );
              })}

              {(busy || thoughts.length > 0) && (
                <div className="w-full" data-answers="2">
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
      <div className="shrink-0 px-4 pb-5 pt-2">
        <div className="mx-auto w-full max-w-[760px]">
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

          <InputGroup className="rounded-panel border border-hairline bg-surface p-1.5 shadow-card">
            <InputGroupTextarea
              aria-label="Message Ergon"
              placeholder="Ask Ergon to research, draft, analyze, or coordinate a task..."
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
                        onClick={() => fileInputRef.current?.click()}
                      >
                        <Paperclip className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                      </Button>
                    }
                  />
                  <TooltipContent>Attach files</TooltipContent>
                </Tooltip>

                <VoiceDrawer
                  threadId={threadId}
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
