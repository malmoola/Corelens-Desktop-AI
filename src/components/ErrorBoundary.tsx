import { Component, type ErrorInfo, type ReactNode } from 'react';
import { t } from '../i18n';
import { reportBoundaryError } from '../lib/unhandled';

/**
 * Keeps one broken component from taking the application with it.
 *
 * A backup whose event payload arrived in an unexpected shape threw while
 * rendering, React unmounted the whole tree, and the user was left with
 * an empty dark window — no message, no way back, work still unsaved in
 * memory. A diagram tool that can lose an afternoon to a render error is not
 * one anybody should trust.
 *
 * So a fault is caught here and reported where it happened: the rest of the
 * interface keeps working, the error text is shown rather than swallowed, and
 * "Try again" re-renders the subtree once the cause is gone.
 *
 * One of these stands round the whole application, as the last resort
 * (`wholeWindow`): what fails outside every panel's own boundary (the frame
 * the panels stand in, a strip, a banner) is caught there. Nothing of the
 * interface is left to keep working then, so it says that instead, and
 * that the project is not gone: the document lives in the store, outside
 * what is drawn. It offers the same "Try again", and a reload of the page,
 * which comes back in the open project with unsaved work on offer.
 */
interface Props {
  children: ReactNode;
  /** What broke, in the user's terms — "The backups panel". */
  what: string;
  /** The boundary round the whole application. */
  wholeWindow?: boolean;
}

interface State {
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    // Console rather than a silent swallow: the stack is what makes the next
    // one findable, and there is no telemetry to send it to. The app's own
    // log on this machine is told too, as one cleaned line.
    console.error(`${this.props.what} failed to render`, error, info.componentStack);
    reportBoundaryError(this.props.what, error);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    if (this.props.wholeWindow) {
      return (
        <div className="cv-app cv-window-failed">
          <div className="cv-boundary" role="alert" data-region="window-failed">
            <strong>{t('errorBoundary.windowTitle')}</strong>
            <p className="cv-help">{t('errorBoundary.windowBody')}</p>
            <pre className="cv-boundary-detail">{error.message}</pre>
            <div className="cv-window-failed-actions">
              <button type="button" className="cv-btn" data-action="window-retry" onClick={() => this.setState({ error: null })}>
                {t('errorBoundary.tryAgain')}
              </button>
              <button type="button" className="cv-btn" data-action="window-reload" onClick={() => window.location.reload()}>
                {t('errorBoundary.reload')}
              </button>
            </div>
          </div>
        </div>
      );
    }
    return (
      <div className="cv-boundary" role="alert">
        <strong>{this.props.what} stopped working.</strong>
        <p className="cv-help">
          The rest of Corelens is still running and nothing has been lost. If it keeps happening, this is the detail worth reporting:
        </p>
        <pre className="cv-boundary-detail">{error.message}</pre>
        <button type="button" className="cv-btn" onClick={() => this.setState({ error: null })}>
          {t('errorBoundary.tryAgain')}
        </button>
      </div>
    );
  }
}
