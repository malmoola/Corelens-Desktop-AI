// First, so storage kept under the app's earlier name is moved before the
// store reads it.
import './lib/renamedStorage';
import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { ErrorBoundary } from './components/ErrorBoundary';
import { setLocale, t } from './i18n';
import { watchClippedFields } from './lib/clippedTitle';
import { ipc } from './lib/ipc';
import { createErrorReporter, setErrorReporter, watchUnhandled } from './lib/unhandled';
import { useStore } from './state/store';
import './styles.css';
import './themes/blueprint-classic.css';

// An error in the page reaches the app's log on this machine: a part that
// failed to render, an exception nothing caught, a promise nobody handled.
const errors = createErrorReporter((r) => void ipc.logClientError(r));
setErrorReporter(errors);

// A fire-and-forget call that failed says so in the status bar
// rather than in a console the bundle has no window for.
watchUnhandled(window, (line) => useStore.getState().setStatusMessage(line), errors);

// A field too short for its value says the rest when pointed at.
watchClippedFields();

// The system's language, where there is a catalogue for it; English
// otherwise, which today is always.
setLocale(navigator.language || 'en');

// The last resort: what fails to draw outside every panel's own boundary
// is caught here, so the window says what failed and how to go on rather
// than going empty.
ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <ErrorBoundary wholeWindow what={t('errorBoundary.window')}>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
