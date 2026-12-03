# ryza-fr-patcher

Patcheur qui installe la traduction française d'Atelier Ryza 1 DX (Steam). Linux et Windows.

```
cargo build --release -p patcher
ryzafr-patcher install <jeu> <traduction.afr>
ryzafr-patcher uninstall <jeu>
```

Sans argument, le patcheur ouvre une fenêtre. Il n'installe que les `.afr` signés par l'équipe.

Licence GPL-3.0-or-later (voir `LICENSE` et `THIRD_PARTY.md`).
