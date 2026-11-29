import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './style.css';

function App() {
  const [route, setRoute] = useState(location.hash || '#/');
  const [name, setName] = useState('');
  const [saved, setSaved] = useState('');
  const [network, setNetwork] = useState('pending');
  useEffect(() => {
    const update = () => setRoute(location.hash || '#/');
    window.addEventListener('hashchange', update);
    try { setSaved(localStorage.getItem('velarium-fixture') || ''); }
    catch { setSaved('storage unavailable'); }
    fetch('./fixture.json').then(r => {
      if (!r.ok) throw new Error('HTTP ' + r.status);
      return r.json();
    }).then(data => setNetwork(data.status)).catch(() => setNetwork('failed'));
    return () => window.removeEventListener('hashchange', update);
  }, []);
  function save(event) {
    event.preventDefault();
    try { localStorage.setItem('velarium-fixture', name); setSaved(name); }
    catch { setSaved('storage unavailable'); }
  }
  return <main><h1>Velarium SPA compatibility</h1>
    <nav><a href="#/">Home</a> <a href="#/details">Details</a></nav>
    <h2>{route === '#/details' ? 'Details' : 'Home'}</h2>
    <form onSubmit={save}><label>Test value <input value={name} onChange={e => setName(e.target.value)} /></label><button>Save</button></form>
    <p>Stored: <output>{saved}</output></p>
    <p>Fetch: <output>{network}</output></p>
  </main>;
}
createRoot(document.getElementById('root')).render(<App />);
