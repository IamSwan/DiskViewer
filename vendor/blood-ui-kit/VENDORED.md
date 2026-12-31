# blood-ui-kit, vendored

From <https://github.com/NoxLoveYa/blood-ui-kit>: version 0.1.7 plus the widgets proposed there, unchanged otherwise.

It is copied here because those widgets are not in a published version yet. Once they are merged, a git submodule at
a tag can replace this folder.

Don't edit these files. Change the kit in its own repository, then refresh the copy.

## Refresh

From the root of Disk Viewer, with a checkout of the kit at `..\kit` and the wanted commit or tag as `REF`:

```powershell
git -C ..\kit archive -o "$env:TEMP\kit.tar" REF kit desktop installer tools/release.ps1 package.lock .gitattributes LICENSE-APACHE LICENSE-MIT
Remove-Item vendor\blood-ui-kit\kit, vendor\blood-ui-kit\desktop, vendor\blood-ui-kit\installer -Recurse
tar -xf "$env:TEMP\kit.tar" -C vendor\blood-ui-kit
Copy-Item vendor\blood-ui-kit\package.lock package.lock
.\build.ps1 -Setup
```

`installer/app.iss` and `installer/setup.iss` of Disk Viewer started as copies of the kit's. Compare them with the
kit's after a refresh.

The fonts in `kit/fonts` are under `kit/fonts/OFL.txt`; the rest is under `LICENSE-MIT` or `LICENSE-APACHE`.
