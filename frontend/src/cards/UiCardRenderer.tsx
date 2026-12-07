import { PermissionGateCard } from "@/cards/PermissionGateCard";
import { SetupWizardCard } from "@/cards/SetupWizardCard";
import { SwarmProgressCard } from "@/cards/SwarmProgressCard";
import { DeliverableCard } from "@/cards/DeliverableCard";
import { DataOutputCard } from "@/cards/DataOutputCard";
import { SummaryCard } from "@/cards/SummaryCard";
import { SupportTicketCard } from "@/cards/SupportTicketCard";
import { QuickChoiceCard } from "@/cards/QuickChoiceCard";
import type { UiCard, UiCardActionPayload } from "@/lib/v050";

export function UiCardRenderer({
  card,
  onAction,
  onOpenFile,
  onOpenLiveView,
}: {
  card: UiCard;
  onAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
  onOpenFile: (path: string) => void;
  onOpenLiveView: (swarmId: string) => void;
}) {
  switch (card.kind) {
    case "PermissionGateCard":
      return <PermissionGateCard card={card} onAction={onAction} />;
    case "SetupWizardCard":
      return <SetupWizardCard card={card} onAction={onAction} />;
    case "SwarmProgressCard":
      return <SwarmProgressCard card={card} onOpenLiveView={onOpenLiveView} />;
    case "DeliverableCard":
      return <DeliverableCard card={card} onOpenFile={onOpenFile} />;
    case "DataOutputCard":
      return <DataOutputCard card={card} />;
    case "SummaryCard":
      return <SummaryCard card={card} />;
    case "SupportTicketCard":
      return <SupportTicketCard card={card} />;
    case "QuickChoiceCard":
      return <QuickChoiceCard card={card} onAction={onAction} />;
  }
}
