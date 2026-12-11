import { Component, type ErrorInfo, type ReactNode } from "react";

interface State {
  error: Error | null;
}

/**
 * Catches render errors so a single broken component can never blank the whole
 * window. Shows the error inline with a recovery button instead.
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("render error:", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="crash-screen">
        <div className="crash-card">
          <h2>界面出现异常</h2>
          <p className="crash-msg">{error.message || String(error)}</p>
          <div className="crash-actions">
            <button className="btn primary" onClick={() => this.setState({ error: null })}>
              重试
            </button>
            <button className="btn ghost" onClick={() => window.location.reload()}>
              重新加载
            </button>
          </div>
        </div>
      </div>
    );
  }
}