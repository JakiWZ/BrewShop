# BrewShop

Un'app nativa e veloce per macOS che usa [Homebrew](https://brew.sh): sfoglia tutto il catalogo, installa, aggiorna e rimuove formule e cask, gestisce servizi e tap, e ti avvisa quando c'è qualcosa da aggiornare. Senza Terminale.

Gratuita e open source (MIT). Scritta in Rust con [egui](https://github.com/emilk/egui). Interfaccia in italiano e inglese.

*Read in English: [README.md](README.md).*

## Funzioni

- **Scopri** le app a schede, ordinate per installazioni degli ultimi 30 giorni, con un filtro per categoria (indovinata dalla descrizione) e in cima gli aggiornamenti e i pacchetti da controllare. Ci sono tutte le formule e i cask dell'API ufficiale di Homebrew. La ricerca guarda nome, titolo e descrizione e mette per primi i nomi esatti e quelli che iniziano con il testo cercato.
- **Installa, aggiorna, reinstalla, disinstalla**, disinstalla con `--zap` (sposta anche i dati nel Cestino; serve una seconda conferma), blocca e sblocca le formule.
- **Aggiornamenti come vuoi**: un pacchetto, una selezione con le caselle, o tutto. Una versione si può ignorare finché non ne esce una più nuova. Le app che si aggiornano da sole compaiono solo su richiesta e si aggiornano solo dopo una conferma.
- **Annulla** un'operazione in corso; chiudendo la finestra durante un'operazione viene chiesta conferma.
- **Servizi**: avvia, ferma e riavvia `brew services`, compresi quelli di sistema (root) tramite la finestra della password di macOS. Dopo un aggiornamento, BrewShop propone di riavviare i servizi aggiornati.
- **Tap**: elenca, aggiunge e rimuove archivi di terze parti. I loro pacchetti mostrano descrizione e versione reali.
- **Avvisi dove servono**: pacchetti deprecati e disabilitati sono segnalati, le note di Homebrew sono visibili, e prima di rimuovere una formula vedi chi la usa.
- **Manutenzione**: `brew doctor`, `brew cleanup`, esportazione di un `Brewfile` e installazione da un `Brewfile`.
- **Notifiche in background**: un LaunchAgent facoltativo controlla gli aggiornamenti ogni 15 minuti oppure ogni 1, 6 o 24 ore, e avvisa solo quando c'è un nuovo pacchetto da aggiornare.
- **Funziona anche offline**: il catalogo salvato compare subito, le azioni di rete si disattivano se il catalogo non è raggiungibile (con «Lavora comunque») e tornano da sole.
- **Veloce e leggera**: letture di `brew` in parallelo, risultati di ricerca in cache, CPU vicina allo 0% a riposo.
- **Tastiera**: ⌘F ricerca, ⌘1–⌘7 sezioni, ↑/↓ selezione, Esc. Nessuna scorciatoia installa, aggiorna o rimuove.

## Installazione

Servono macOS (Apple Silicon o Intel) e [Homebrew](https://brew.sh).

### Da una release (senza Rust)

1. Scarica `BrewShop-<versione>.dmg` dalla pagina [Releases](https://github.com/JakiWZ/BrewShop/releases). Accanto c'è il file `.sha256`: `shasum -a 256 -c BrewShop-<versione>.dmg.sha256`.
2. Apri il DMG e trascina **BrewShop** in **Applicazioni**.
3. Primo avvio: BrewShop è firmata ad hoc, non notarizzata da Apple (la notarizzazione richiede un account sviluppatore a pagamento). macOS rifiuta il doppio clic. Fai clic destro sull'app, scegli **Apri**, poi di nuovo **Apri**. Se macOS rifiuta ancora: `xattr -dr com.apple.quarantine /Applications/BrewShop.app`.
4. Facoltativo: attiva **Impostazioni > Notifiche > Controllo in background**.

### Dal sorgente

```sh
git clone https://github.com/JakiWZ/BrewShop.git
cd BrewShop
./install.sh
```

Serve [Rust](https://rustup.rs) 1.89 o più recente. `install.sh` compila e crea:

| Cosa | Dove |
|------|------|
| L'app (firmata ad hoc) | `/Applications/BrewShop.app` |
| Finestra della password | `BrewShop.app/Contents/Resources/askpass.sh` |
| Controllo in background (ogni 6 h e all'accesso; reinstallando resta come l'hai impostato in Impostazioni) | `~/Library/LaunchAgents/com.jaki.brewshop.notify.plist` |

Lo script prepara, firma e verifica la nuova app prima di toccare quella installata, tiene un backup verificato in `~/BrewShop-backup-<data>.noindex`, non parte se BrewShop è aperto e ripristina la versione precedente se qualcosa fallisce dopo la sostituzione.

### Disinstallazione

```sh
launchctl bootout gui/$(id -u)/com.jaki.brewshop.notify
rm ~/Library/LaunchAgents/com.jaki.brewshop.notify.plist
rm -rf ~/Applications/BrewShop.app /Applications/BrewShop.app
rm -rf ~/Library/Caches/brewshop ~/Library/Application\ Support/BrewShop ~/Library/Logs/BrewShop
```

## Uso

La guida completa è il manuale utente, disponibile anche dentro l'app (⌘7): [Italiano](MANUALE.md), [English](MANUAL.en.md).

All'inizio sono mostrati solo i cask (app con finestra). Attiva *Mostra anche gli strumenti da terminale* nelle impostazioni per vedere formule, pacchetti installati da te e servizi.

## Come funziona

In breve; i dettagli sono in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (in inglese).

- **Catalogo**: `formula.json` e `cask.json` da [formulae.brew.sh](https://formulae.brew.sh/docs/api/), salvati in `~/Library/Caches/brewshop`. All'avvio la copia salvata compare subito e viene aggiornata in background. L'aggiornamento è tutto o niente: i due file vengono scaricati, analizzati e controllati, e solo allora sostituiscono i precedenti.
- **Stato**: installati, aggiornabili, tap e servizi vengono da comandi `brew` di sola lettura lanciati in parallelo, dopo ogni azione e ogni 15 minuti con la finestra visibile.
- **Comandi**: ogni azione lancia `brew` come processo figlio con gli argomenti passati uno per uno, mai tramite una shell. Verbi e nomi dei pacchetti sono controllati prima di eseguire.
- **Concorrenza**: i comandi che modificano Homebrew prendono un lock esclusivo condiviso dall'app e dal controllo in background.
- **Controllo in background**: `brewshop --notify` esegue `brew update`, legge lo stato e notifica. Registra solo gli esiti (mai i nomi dei pacchetti) in `~/Library/Logs/BrewShop/notify.log`.

## Privacy e sicurezza

- BrewShop contatta `formulae.brew.sh` (catalogo), ciò che Homebrew stesso scarica e, se *Mostra icone delle app* è attivo, un servizio di Google per le icone che vede i nomi dei siti dei pacchetti che scorri. Disattiva le icone per evitarlo.
- Nessuna telemetria, nessun account, nessuna statistica.
- I permessi di amministratore sono chiesti da Homebrew (alcuni cask), per i servizi di sistema e prima di scaricare un pacchetto non sicuro o di terze parti (deprecato, via http, da un tap di terze parti, o che richiede una dipendenza così) o di installare da un Brewfile, sempre tramite la finestra della password di macOS.

Dettagli e segnalazione di vulnerabilità: [SECURITY.md](SECURITY.md).

## Problemi comuni

Vedi la sezione 9 del [manuale](MANUALE.md).

## Limiti noti

- L'app non è notarizzata: il primo avvio richiede il clic destro descritto sopra.
- BrewShop non si aggiorna da sola e non è ancora installabile con `brew install --cask`.
- Nessun coordinamento con `brew` lanciato dal Terminale nello stesso momento.
- Un comando che gira come root (un servizio di sistema) non si può annullare.

## Contribuire

Segnalazioni e pull request sono benvenute: vedi [CONTRIBUTING.md](CONTRIBUTING.md) (in inglese). Le novità sono in [CHANGELOG.md](CHANGELOG.md).

## Licenza

[MIT](LICENSE)
