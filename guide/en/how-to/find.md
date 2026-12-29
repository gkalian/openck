# Find a form, a text or where something is used

## A form by its name or number

Choose a type in the tree of the Object Window and type in the **Filter** field. It searches Editor IDs, names and Form IDs. To search all types
at once, choose `*All` at the bottom of the tree.

**Show only active (\*) forms** leaves only what is in your plugin. Such forms are marked with an asterisk.

## Text { #text }

**Edit → Find Text** searches all loaded plugins: Editor IDs, texts, names of scripts and their properties.

![The Text Finder: 3768 rows with the word Whiterun](../images/find.png)

A double click on a row opens the form. The first search takes a few seconds: OpenCK builds an index.

## Where a form is used

Right-click a row and choose **Use Info**. There are two lists: the forms that refer to this one and the cells it stands in. A double click on a
cell shows it in Cell View.

## Replace one object with another

**Edit → Search & Replace** changes the objects placed in the world: one to another or by a pattern, for example `Rock*01` to `RockSnow*01`. It
works on a world, a cell or the selection. You see the list before anything is replaced, and one ++ctrl+z++ undoes all of it.

!!! warning

    If you choose no area, everything in all loaded files is replaced. The window warns you about it.
