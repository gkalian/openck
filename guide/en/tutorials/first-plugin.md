# Your first plugin

Let's make the iron sword stronger. The files of the game will not change: the edit goes into your plugin.

## Open the data

1. Choose **File → Data**.
2. Tick `Skyrim.esm`. OpenCK adds the masters of the chosen plugins by itself.
3. Type `MyFirstMod.esp` in the **New plugin** field.
4. Press **OK**.

![The Data window: Skyrim.esm is ticked, the new plugin is MyFirstMod.esp](../images/data.png)

The new plugin is now **active**: all edits are written to it. To go on with it later, select it in the same window and press **Set as Active
File**.

## Find the sword

1. In the Object Window expand **Items** and choose **Weapon**.
2. Type `IronSword` in the **Filter** field.
3. Double-click the row `IronSword` with the Form ID `00012EB7`.

## Change the damage

![The window of the weapon IronSword with the Game Data tab and the model of the sword on the right](../images/form.png)

1. On the **Game Data** tab set **Damage** to `50`.
2. Press **OK**.

Made a mistake? Press ++ctrl+z++.

## Save

Press ++ctrl+s++. The plugin is written to the `Data` folder of the game. OpenCK checks it first; if there are errors, it lists them and asks
whether to save anyway.

## Try it in the game

1. Enable `MyFirstMod.esp` in your mod manager or in the load order of the game. OpenCK does not do that.
2. Start the game and load a save.
3. Open the console and type `player.additem 00012EB7 1`.

The damage shown in the inventory depends on the skills of the character, so it will not be exactly 50, but it will be much higher than
before.

Next: [put an item in the world](first-object.md).
