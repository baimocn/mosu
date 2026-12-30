import React from 'react';
import ReactDOM from 'react-dom/client';
import { UiCraftMotionProvider } from '@/components/motion-kit/motion-primitives/springs';
import { App } from './App';
import './styles/index.css';

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <UiCraftMotionProvider>
      <App />
    </UiCraftMotionProvider>
  </React.StrictMode>
);
