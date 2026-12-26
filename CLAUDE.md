# BrewShop

## Lezioni
- Esegui `cargo clippy --all-targets -- -D warnings` prima di considerare pronto uno step, invece di scoprire i warning al commit: marca `#[cfg(not(test))]` anche le funzioni chiamate solo da codice `#[cfg(not(test))]`, e scrivi gli slice di un elemento con `std::slice::from_ref(&x)` invece di `&[x.clone()]`.
- Chiudi BrewShop (`osascript -e 'quit app "BrewShop"'`) prima di lanciare `install.sh`, invece di lanciarlo con l'app aperta: si rifiuta e va rilanciato.
- Prima di dare un numero all'utente, controlla con un secondo metodo cosa entra nel totale e nel filtro (casi assegnati d'ufficio, pacchetti disabilitati), invece di riportare il primo conteggio.
- Installa le build locali con `git config brewshop.signid` impostato invece che firmate ad-hoc: il permesso Accesso completo al disco è legato alla firma e si perde a ogni build.
- Prima di proporre una modifica all'interfaccia, leggi il codice che decide quel comportamento e cerca nel CHECKPOINT.md se è già stata decisa, invece di giudicare dal solo screenshot.
- Per loghi e icone chiedi un riferimento o lo stile prima della seconda tornata di bozze, invece di continuare a proporre varianti a tentativi.
- Converti gli SVG delle icone con `rsvg-convert` invece che con `sips`, che perde le ombre.
