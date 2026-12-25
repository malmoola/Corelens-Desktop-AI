import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { ErrorBoundary } from './components/ErrorBoundary';
import { setLocale, t } from './i18n';
import { watchClippedFields } from './lib/clippedTitle';
import { markEngine } from './lib/engine';
import { ipc } from './lib/ipc';
import { mendLostPresses } from './lib/lostPress';
import { giveBackScreen } from './lib/presentScreen';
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

// The first press after something was dragged from the palette is told as
// a press on every engine. Ahead of every other listener for one.
mendLostPresses();

// A page loaded again in the middle of a presentation is not presenting,
// and the window it had taken the screen for is given back its frame.
void giveBackScreen();

// Which engine draws the window, said on the root element before anything
// is drawn: the stylesheet has one rule that is for Chromium alone.
markEngine();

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
