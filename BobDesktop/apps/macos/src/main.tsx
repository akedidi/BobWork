import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { I18nProvider } from './i18n';
import { AppDialogProvider } from './components/AppDialog';
import { warmSettingsCache } from './lib/ipc';
import './index.css';

// Warm settings before first navigation so Settings never waits on a cold IPC.
warmSettingsCache();

class RootErrorBoundary extends React.Component<
  React.PropsWithChildren,
  { error: Error | null }
> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    console.error('[UI] Erreur de rendu non récupérée', error, info.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <main style={{ padding: 24, fontFamily: 'system-ui, sans-serif', color: '#18181b' }}>
        <h1 style={{ fontSize: 20, marginBottom: 12 }}>Bob Work n’a pas pu afficher cette vue.</h1>
        <pre data-testid="root-render-error" style={{ whiteSpace: 'pre-wrap', fontSize: 13 }}>
          {this.state.error.stack || this.state.error.message}
        </pre>
      </main>
    );
  }
}

function bootstrap() {
  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <RootErrorBoundary>
        <I18nProvider>
          <AppDialogProvider>
            <App />
          </AppDialogProvider>
        </I18nProvider>
      </RootErrorBoundary>
    </React.StrictMode>
  );

  if (import.meta.env.VITE_BOB_WORK_E2E === '1') {
    void import('@wdio/tauri-plugin').catch((error) => {
      console.error('[E2E] Impossible d’initialiser le pont WebdriverIO', error);
    });
  }
}
bootstrap();

// Désactiver le menu contextuel natif (Reload, Inspect) 
// sauf pour les champs de texte où l'on veut pouvoir faire copier-coller
document.addEventListener('contextmenu', (e) => {
  const target = e.target as HTMLElement;
  if (
    target.tagName === 'INPUT' || 
    target.tagName === 'TEXTAREA' || 
    target.isContentEditable
  ) {
    return;
  }
  e.preventDefault();
});
