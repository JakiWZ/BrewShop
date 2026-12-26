# BrewShop: manuale utente

Guida per chi lo usa per la prima volta. Non serve conoscere Homebrew né il Terminale. English version: [MANUAL.en.md](MANUAL.en.md).

## 1. Cos'è BrewShop

BrewShop è un'app per Mac che installa, aggiorna e rimuove programmi tramite [Homebrew](https://brew.sh), senza scrivere comandi. Funziona come un piccolo negozio di app.

Homebrew distingue due tipi di pacchetti:

- **App (cask)**: programmi con finestra, come Firefox o Visual Studio Code. Sono gli unici mostrati all'inizio.
- **Strumenti (formule)**: programmi da Terminale, come `wget`. Si mostrano dalle Impostazioni (vedi 5).

## 2. Prima di iniziare

- Serve un Mac con [Homebrew](https://brew.sh) già installato.
- Installazione: scarica il DMG dalla pagina delle release e trascina BrewShop in Applicazioni, oppure esegui `./install.sh` nella cartella del progetto. Al primo avvio dal DMG macOS avvisa che l'app non è verificata: aprila con clic destro > Apri.
- Al primo avvio compare "Caricamento catalogo…": BrewShop scarica l'elenco dei pacchetti. Agli avvii successivi mostra subito l'elenco salvato e lo aggiorna in background.
- La lingua (italiano o inglese) segue quella del Mac e si cambia in Impostazioni.

## 3. La finestra

- **Barra in alto**
  - **Scopri**: le app a schede, le più installate negli ultimi 30 giorni per prime (i preferiti in testa), con un filtro per categoria. Ogni scheda ha **Installa**, o **Apri** per le app già installate. In cima ci sono gli aggiornamenti disponibili e le app installate da controllare.
  - **Le mie app**: ciò che hai già sul Mac, per categoria; prima il gruppo *Da controllare* (non sicure, di terze parti o non più trovate). Si apre su *Installati da te* (le app, gli strumenti che hai chiesto tu e quelli da controllare); *Tutti* aggiunge i programmi installati solo come supporto ad altri.
  - **Aggiornamenti**: ciò che ha una versione nuova. Il numero accanto indica quanti.
  - **Servizi**: programmi che girano in background (solo con gli strumenti attivi o se ne esistono).
  - A destra: **Guida**, **Log**, **Impostazioni** e il pallino che dice se il catalogo è aggiornato.
- **Cerca**: filtra la sezione corrente per nome o descrizione. I risultati più pertinenti (nome esatto, poi nomi che iniziano con il testo cercato) vengono per primi.
- **Categorie**: Homebrew non le fornisce, BrewShop le indovina dalle parole della descrizione: qualche app può finire in quella sbagliata o in *Altro*. Ogni categoria mostra sei schede; **Vedi tutte** apre l'elenco completo.
- **Schede**: nome, descrizione ed etichette: *Non sicuro* (rosso), *Terze parti* (arancione: viene solo da un tap esterno, senza altri problemi noti), *Installato* (verde), *Aggiornabile* (arancione), *Bloccato* e *Strumento* (grigio).
- **Dettagli**: clicca una scheda per aprire la pagina del pacchetto con descrizione, versione, sito web, dipendenze, note di Homebrew e pulsanti. *Indietro* o Esc riporta all'elenco.
- **Attività (in basso)**: mostra in diretta cosa sta facendo Homebrew. Si apre da sola quando parte un'operazione e ha il pulsante **Annulla**.

Dimensione e posizione della finestra vengono ricordate.

## 4. Cosa puoi fare

### Cercare e installare un'app
1. In **Scopri** scrivi il nome nella ricerca.
2. Clicca la scheda giusta.
3. Premi **Installa** e attendi: l'avanzamento è nel cassetto *Attività*.

Alcune app chiedono la password del Mac: vedi 8. Un pacchetto *Deprecato* si può ancora installare ma Homebrew prevede di rimuoverlo; uno *Disabilitato* non si può installare.

### Aggiornare
- **Una sola app**: in **Aggiornamenti** premi **Aggiorna** sulla sua riga.
- **Alcune**: spunta le caselle a sinistra delle righe e premi **Aggiorna selezionati (N)**.
- **Tutto**: premi **Aggiorna tutto (N)** in alto a destra.
- **Ignorare una versione**: dal menu «…» della riga scegli *Ignora questa versione*. Il pacchetto sparisce dagli aggiornamenti e dalle notifiche finché non esce una versione più nuova; lo ritrovi nella riga *Ignorati* e un clic lo ripristina. «Aggiorna tutto» non tocca i pacchetti ignorati.
- **Ricarica** scarica di nuovo il catalogo e controlla se ci sono novità. Usalo se una versione appena uscita non compare.
- Di solito non serve: all'avvio, quando torni sulla finestra (al massimo ogni 10 minuti) e periodicamente BrewShop aggiorna da solo, in silenzio, l'elenco di Homebrew e i pacchetti installati, anche le modifiche fatte dal Terminale.
- Le app che si aggiornano da sole (Chrome, Claude…) compaiono solo se lo attivi in Impostazioni. Portano la scritta *si aggiorna da sola* e il pulsante **Reinstalla**; «Aggiorna tutto» chiede conferma perché potrebbero chiudersi.
- Homebrew a volte propone di aggiornare un'app alla stessa versione che hai già (succede con app come DataGrip, perché la versione scritta dentro l'app è in un formato diverso). BrewShop non la mostra: non ci sarebbe niente da installare.
- *app non trovata* al posto del pulsante: l'app non è più in Applicazioni (cancellata o spostata a mano) e Homebrew non può aggiornarla. Se l'hai cancellata, apri i dettagli e usa **Disinstalla**.
- Gli strumenti bloccati (vedi sotto) non compaiono tra gli aggiornamenti.
- Dopo l'aggiornamento di uno strumento che gira come servizio, BrewShop propone di riavviarlo: finché non lo fai gira la versione vecchia.

### Annullare un'operazione
Nel cassetto *Attività* premi **Annulla**: il comando di Homebrew viene interrotto. Un'installazione fermata a metà può dover essere rilanciata. Se chiudi la finestra durante un'operazione, BrewShop chiede prima conferma.

### Reinstallare
Nei dettagli di un pacchetto installato, menu «…» > **Reinstalla**: scarica e installa di nuovo la versione attuale.

### Disinstallare
1. Apri i dettagli dell'app.
2. Nella **Zona pericolosa** premi **Disinstalla**. Serve un secondo clic su *Confermi? Clicca di nuovo*.
3. **Disinstalla e sposta i dati nel Cestino** toglie anche le impostazioni e i file dell'app. Finiscono nel Cestino (poche app li cancellano direttamente): lo spazio torna libero quando lo svuoti.
4. Per uno strumento vengono tolte tutte le versioni installate, anche se è bloccato.
5. Se lo strumento ha un servizio attivo, viene prima fermato (per un servizio di sistema macOS chiede la password). Un servizio avviato come root lascia a root la cartella dello strumento: BrewShop la restituisce al tuo utente (di nuovo con la password) e completa la disinstallazione.

### Preferiti
La stella a destra di ogni riga aggiunge o toglie l'app dai preferiti. Il nome dei preferiti è colorato.

### Bloccare gli aggiornamenti (solo strumenti)
Nei dettagli, dal menu **…**, **Blocca aggiornamenti** impedisce che un programma cambi versione. **Sblocca aggiornamenti** lo ripristina.

### Servizi
In **Servizi** scegli un servizio e usa **Avvia**, **Ferma** o **Riavvia**. Hanno effetto subito. I servizi di sistema (root) chiedono la password di amministratore.

## 5. Impostazioni

**Visualizzazione**
- *Mostra anche gli strumenti da terminale*
- *Mostra anche le app che si aggiornano da sole*
- **Lingua**: Italiano o English.
- **Tema**: Sistema, Chiaro, Scuro.
- **Densità lista**: Normale o Compatta.
- *Mostra descrizioni* e *Mostra icone delle app* (scarica le icone dai siti web tramite un servizio di Google, che vede i nomi dei siti).

**Notifiche**
- *Controllo in background*: acceso, BrewShop controlla gli aggiornamenti anche ad app chiusa, ogni 15 minuti oppure ogni 1, 6 o 24 ore.

**Manutenzione** (ogni voce dice se legge o modifica)
- **Controlla (brew doctor)**: cerca problemi in Homebrew. Non cambia nulla.
- **Pulisci (brew cleanup)**: elimina vecchie versioni e cache. Attenzione: libera spazio ma non si annulla. BrewShop non lo lancia mai da solo.
- **Rimuovi dipendenze inutilizzate (brew autoremove)**: disinstalla gli strumenti rimasti solo come dipendenza di pacchetti già tolti. Disinstallare un pacchetto non le toglie da solo.
- **Esporta Brewfile sulla Scrivania**: salva l'elenco dei tuoi pacchetti in un file `Brewfile`. Se esiste già, non lo sovrascrive.
- **Installa dal Brewfile sulla Scrivania**: installa tutto ciò che il `Brewfile` elenca, per esempio quello esportato da un altro Mac.

**Tap**: gli archivi di pacchetti di terze parti. Puoi aggiungerne uno scrivendo `utente/repo` e rimuoverlo con due clic.

**Informazioni**: versione e posizione dei file di BrewShop.

## 6. Scorciatoie da tastiera

| Tasti | Azione |
|-------|--------|
| Cmd+F | Vai alla ricerca |
| Cmd+1 ... Cmd+7 | Scopri, Le mie app, Aggiornamenti, Servizi, Impostazioni, Log, Guida |
| Freccia su / giù | Sposta la selezione |
| Esc | Cancella la ricerca o torna indietro |

Nessuna scorciatoia installa, aggiorna o rimuove: serve sempre un clic.

## 7. Notifiche in background

Con il controllo in background acceso, BrewShop controlla gli aggiornamenti anche ad app chiusa e mostra una notifica quando c'è un nuovo pacchetto da aggiornare (quelli già segnalati non vengono ripetuti). Si accende e si spegne in *Impostazioni > Notifiche*; non si accende se BrewShop è aperto direttamente dal DMG: prima spostalo in Applicazioni. Se non ricevi le notifiche: *Impostazioni di Sistema > Notifiche > BrewShop*.

## 8. Password amministratore

Alcune app (driver, estensioni…) e i servizi di sistema richiedono i permessi di amministratore. BrewShop mostra la finestra di macOS per inserire la password. Se non la inserisci, l'operazione non parte.

## 9. Problemi comuni

| Problema | Cosa fare |
|----------|-----------|
| Pulsanti grigi (offline) | Manca la connessione al catalogo. Si riattivano da soli quando torna; se il resto della rete funziona premi **Lavora comunque** nell'avviso. |
| "Catalogo non aggiornato" / "non disponibile" | L'ultimo scaricamento è fallito; viene usata la copia precedente. Premi **Riprova**. |
| "Homebrew non leggibile" | Homebrew non risponde. BrewShop tiene l'ultimo elenco buono; passa il mouse sull'avviso e guarda **Log**. |
| Un'operazione non finisce mai | Premi **Annulla** nel cassetto Attività. |
| Errore "Full Disk Access" disinstallando un'app | Abilita BrewShop in *Impostazioni di Sistema > Privacy e sicurezza > Accesso completo al disco* e riavvialo. |
| Errore `Cannot resume` nel download | BrewShop riprova da solo una volta. Se persiste, riprova più tardi. |
| Errore 429 o 502 | Il sito del produttore è sovraccarico: riprova più tardi. |
| Una versione nuova non c'è | Premi **Ricarica**. |

## 10. Glossario

- **Cask**: app con interfaccia grafica.
- **Formula**: programma da Terminale.
- **Pin / Blocca**: impedisce l'aggiornamento di un pacchetto.
- **Zap**: disinstallazione che sposta anche i dati dell'app nel Cestino.
- **Brewfile**: file di testo con l'elenco dei pacchetti, utile per rifare l'installazione su un altro Mac.
- **Servizio**: programma che resta attivo in background.
- **Tap**: archivio di pacchetti di terze parti aggiunto a Homebrew.
