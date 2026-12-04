import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button } from "@/components/ui/button";

type Props = { children: ReactNode; label?: string };
type State = { error: Error | null };

/**
 * Last line of defence: a render error inside one surface must never blank the whole workspace.
 * v0.51.0: added after the Inspector sheet crashed the app when /api/harness/status changed shape.
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Ergon UI render error", error, info.componentStack);
  }

  private retry = () => {
    this.setState({ error: null });
  };

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div role="alert" className="grid min-h-dvh place-items-center bg-canvas p-6 text-ink">
        <div className="flex w-full max-w-md flex-col gap-3 rounded-lg border border-hairline bg-surface p-5 shadow-card">
          <h1 className="text-title font-medium text-ink">This view stopped rendering</h1>
          <p className="text-sm text-ink-2">
            {this.props.label ?? "Ergon"} hit an unexpected error. Your workspace data is untouched.
          </p>
          <pre className="max-h-32 overflow-auto rounded-md bg-board p-2 font-mono text-xs text-ink-2">
            {String(error.message || error)}
          </pre>
          <div className="flex flex-wrap items-center gap-2">
            <Button onClick={() => window.location.reload()}>Reload Ergon</Button>
            <Button variant="ghost" onClick={this.retry}>
              Try again
            </Button>
          </div>
        </div>
      </div>
    );
  }
}
