import { Bot, Brain, Compass, Flame, Heart, Leaf, Rocket, Sparkles, Star, Zap, type LucideIcon } from "lucide-react";

/** The pictures a person can give their agent; the same keys the agent itself can choose. */
export const AGENT_ICONS: Record<string, LucideIcon> = { bot: Bot, sparkles: Sparkles, brain: Brain, rocket: Rocket, leaf: Leaf, flame: Flame, star: Star, bolt: Zap, heart: Heart, compass: Compass };

export function AgentIcon({ name, className }: { name?: string; className?: string }) {
  const Icon = AGENT_ICONS[name ?? ""] ?? Bot;
  return <Icon className={className} strokeWidth={1.5} aria-hidden="true" />;
}
