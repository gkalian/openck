# Check and clean a plugin

## Check

**File → Validate Loaded Data** looks for what would spoil a save or crash the game. A double click on a finding opens the form. The findings
themselves are in Russian for now.

Before releasing a mod, one command that runs all the checks is handier:

```
openck.exe release MyMod.esp -o report.md
```

## Clean

**Extensions → Clean Plugin** finds:

- **ITM**: records identical to the master. They appear when you open someone else's form and change nothing;
- **UDR**: deleted references to objects of the masters. Another mod that refers to such an object will crash the game.

**Clean** removes the ITM records and brings the deleted objects back, disabled and hidden under the map. All of it is one undo step.

Deleted navmeshes are only shown: they have to be fixed by hand.

## The same from the command line

```
openck.exe clean MyMod.esp
openck.exe clean MyMod.esp -o C:\Clean\MyMod.esp
```

Without `-o` the command only shows what it has found. It never changes the original file.
