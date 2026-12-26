# Navigazione a pillola e Discover per popolarità

**Intento:** le correzioni precedenti non cambiavano l'uso dell'app. Far scoprire i pacchetti, installarli e aprire le app senza passare dal dettaglio.

**Approcci:** A) barra in alto, Scopri per popolarità (scelto, con navigazione a pillola); B) barra laterale (già sostituita il 18 dicembre); C) elenco con dettaglio fisso (il più costoso).

**Progetto**
1. Due pillole in alto: sezioni centrate, Guida/Log/Impostazioni a destra. Voce attiva nel colore di accento. Se non c'è spazio, le sezioni scorrono a sinistra senza sovrapporsi.
2. Scopri: griglia unica ordinata per installazioni degli ultimi 30 giorni (preferiti prima), categorie come filtri. Dati da `formulae.brew.sh/api/analytics` (`cask-install`, `install-on-request`), scaricati con il catalogo e tenuti in cache; senza dati resta l'ordine alfabetico.
3. «Installa» sulla scheda, stesso percorso di oggi (password compresa).
4. «Apri» sulle app installate il cui `.app` esiste.

**Non obiettivi:** barra laterale, nuove dipendenze, valutazioni o recensioni.
