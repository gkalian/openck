# Покрытие схемы записей

Сгенерировано `tools/xedit-import` (xEdit `ecda986`) — не править руками. Как схема разбирает реальные файлы — `crates/openck-model/COVERAGE.md`.

**Итог:** в схеме 134 из 134 типов записей; из MVP (★) — 33 из 33.

## Что не поддержано

Вид конструкции xEdit → типы записей, которые она блокирует (★ — MVP).

| Вид | Типов | Типы |
|---|---|---|

## Типы записей

| Тип | Имя | В схеме | Что блокирует |
|---|---|---|---|
| AACT | Action | ✅ | |
| ACHR | Placed NPC | ✅ | |
| ACTI ★ | Activator | ✅ | |
| ADDN | Addon Node | ✅ | |
| ALCH ★ | Ingestible | ✅ | |
| AMMO ★ | Ammunition | ✅ | |
| ANIO | Animated Object | ✅ | |
| APPA | Alchemical Apparatus | ✅ | |
| ARMA ★ | Armor Addon | ✅ | |
| ARMO ★ | Armor | ✅ | |
| ARTO | Art Object | ✅ | |
| ASPC | Acoustic Space | ✅ | |
| ASTP | Association Type | ✅ | |
| AVIF | Actor Value Information | ✅ | |
| BOOK ★ | Book | ✅ | |
| BPTD | Body Part Data | ✅ | |
| CAMS | Camera Shot | ✅ | |
| CELL | Cell | ✅ | |
| CLAS | Class | ✅ | |
| CLDC | CLDC | ✅ | |
| CLFM | Color | ✅ | |
| CLMT | Climate | ✅ | |
| COBJ ★ | Constructible Object | ✅ | |
| COLL | Collision Layer | ✅ | |
| CONT ★ | Container | ✅ | |
| CPTH | Camera Path | ✅ | |
| CSTY | Combat Style | ✅ | |
| DEBR | Debris | ✅ | |
| DIAL | Dialog Topic | ✅ | |
| DLBR | Dialog Branch | ✅ | |
| DLVW | Dialog View | ✅ | |
| DOBJ | Default Object Manager | ✅ | |
| DOOR ★ | Door | ✅ | |
| DUAL | Dual Cast Data | ✅ | |
| ECZN | Encounter Zone | ✅ | |
| EFSH | Effect Shader | ✅ | |
| ENCH ★ | Enchantment | ✅ | |
| EQUP | Equip Type | ✅ | |
| EXPL | Explosion | ✅ | |
| EYES | Eyes | ✅ | |
| FACT | Faction | ✅ | |
| FLOR ★ | Flora | ✅ | |
| FLST ★ | FormID List | ✅ | |
| FSTP | Footstep | ✅ | |
| FSTS | Footstep Set | ✅ | |
| FURN ★ | Furniture | ✅ | |
| GLOB ★ | Global | ✅ | |
| GMST ★ | Game Setting | ✅ | |
| GRAS | Grass | ✅ | |
| HAIR | HAIR | ✅ | |
| HAZD | Hazard | ✅ | |
| HDPT | Head Part | ✅ | |
| IDLE | Idle Animation | ✅ | |
| IDLM | Idle Marker | ✅ | |
| IMAD | Image Space Adapter | ✅ | |
| IMGS | Image Space | ✅ | |
| INFO | Dialog response | ✅ | |
| INGR ★ | Ingredient | ✅ | |
| IPCT | Impact | ✅ | |
| IPDS | Impact Data Set | ✅ | |
| KEYM ★ | Key | ✅ | |
| KYWD ★ | Keyword | ✅ | |
| LAND | Landscape | ✅ | |
| LCRT | Location Reference Type | ✅ | |
| LCTN | Location | ✅ | |
| LENS | Lens Flare | ✅ | |
| LGTM | Lighting Template | ✅ | |
| LIGH ★ | Light | ✅ | |
| LSCR | Load Screen | ✅ | |
| LTEX | Landscape Texture | ✅ | |
| LVLI ★ | Leveled Item | ✅ | |
| LVLN ★ | Leveled NPC | ✅ | |
| LVSP ★ | Leveled Spell | ✅ | |
| MATO | Material Object | ✅ | |
| MATT | Material Type | ✅ | |
| MESG | Message | ✅ | |
| MGEF ★ | Magic Effect | ✅ | |
| MISC ★ | Misc. Item | ✅ | |
| MOVT | Movement Type | ✅ | |
| MSTT ★ | Moveable Static | ✅ | |
| MUSC | Music Type | ✅ | |
| MUST | Music Track | ✅ | |
| NAVI | Navmesh Info Map | ✅ | |
| NAVM | Navmesh | ✅ | |
| NPC_ ★ | Non-Player Character | ✅ | |
| OTFT ★ | Outfit | ✅ | |
| PACK | Package | ✅ | |
| PARW | Placed Arrow | ✅ | |
| PBAR | Placed Barrier | ✅ | |
| PBEA | Placed Beam | ✅ | |
| PCON | Placed Cone/Voice | ✅ | |
| PERK | Perk | ✅ | |
| PFLA | Placed Flame | ✅ | |
| PGRE | Placed Projectile | ✅ | |
| PHZD | Placed Hazard | ✅ | |
| PLYR | Player Reference | ✅ | |
| PMIS | Placed Missile | ✅ | |
| PROJ | Projectile | ✅ | |
| PWAT | PWAT | ✅ | |
| QUST | Quest | ✅ | |
| RACE | Race | ✅ | |
| REFR | Placed Object | ✅ | |
| REGN | Region | ✅ | |
| RELA | Relationship | ✅ | |
| REVB | Reverb Parameters | ✅ | |
| RFCT | Visual Effect | ✅ | |
| RGDL | Ragdoll | ✅ | |
| SCEN | Scene | ✅ | |
| SCOL | Static Collection | ✅ | |
| SCPT | SCPT | ✅ | |
| SCRL ★ | Scroll | ✅ | |
| SHOU | Shout | ✅ | |
| SLGM ★ | Soul Gem | ✅ | |
| SMBN | Story Manager Branch Node | ✅ | |
| SMEN | Story Manager Event Node | ✅ | |
| SMQN | Story Manager Quest Node | ✅ | |
| SNCT | Sound Category | ✅ | |
| SNDR | Sound Descriptor | ✅ | |
| SOPM | Sound Output Model | ✅ | |
| SOUN | Sound Marker | ✅ | |
| SPEL ★ | Spell | ✅ | |
| SPGD | Shader Particle Geometry | ✅ | |
| STAT ★ | Static | ✅ | |
| TACT | Talking Activator | ✅ | |
| TES4 | Main File Header | ✅ | |
| TREE ★ | Tree | ✅ | |
| TXST | Texture Set | ✅ | |
| VOLI | Volumetric Lighting | ✅ | |
| VTYP | Voice Type | ✅ | |
| WATR | Water | ✅ | |
| WEAP ★ | Weapon | ✅ | |
| WOOP | Word of Power | ✅ | |
| WRLD | Worldspace | ✅ | |
| WTHR | Weather | ✅ | |

## Коллбэки разбора

Коллбэки xEdit, без которых часть подзаписей типов в схеме не разобрать (decider union, счётчик массива). Переводятся вручную в `crates/openck-model/src/callbacks.rs`; пока коллбэк не переведён, такие подзаписи хранятся байтами — без потерь. «Переведён» импортёр определяет по имени коллбэка в этом файле.

Переведено 27 из 27.

| Коллбэк | Переведён | Типы |
|---|---|---|
| `wbacbsleveldecider` | ✅ | NPC_ |
| `wbbookteachesdecider` | ✅ | BOOK |
| `wbcoedownerdecider` | ✅ | COBJ, CONT, LVLI, LVLN, NPC_, QUST |
| `wbconditioncompvaluedecider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbconditionparam1decider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbconditionparam2decider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbconditionparam3decider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbconditionreferencedecider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbconditionvatsvalueparamdecider` | ✅ | ALCH, COBJ, CPTH, ENCH, FACT, IDLE, INFO, INGR, LSCR, MESG, MGEF, MUST, PACK, PERK, QUST, SCEN, SCRL, SMBN, SMEN, SMQN, SNDR, SPEL |
| `wbepfddecider` | ✅ | PERK |
| `wbgmstuniondecider` | ✅ | GMST |
| `wbmgefassocitemdecider` | ✅ | MGEF |
| `wbmodelinfodecider` | ✅ | ACTI, ADDN, ALCH, AMMO, ANIO, APPA, ARMA, ARMO, ARTO, BOOK, BPTD, CAMS, CLMT, CONT, DEBR, DOOR, EXPL, FLOR, FURN, GRAS, HAZD, HDPT, IDLM, INGR, IPCT, KEYM, LIGH, LVLN, MATO, MISC, MSTT, NPC_, PROJ, RACE, SCOL, SCRL, SLGM, STAT, TACT, TREE, WEAP, WRLD, WTHR |
| `wbnaviislanddatadecider` | ✅ | NAVI |
| `wbnaviparentdecider` | ✅ | NAVI |
| `wbnavmeshgridcounter` | ✅ | NAVM |
| `wbnvnmparentdecider` | ✅ | NAVM |
| `wbperkdatadecider` | ✅ | PERK |
| `wbpubpackcnamdecider` | ✅ | PACK |
| `wbsceneactiontypedecider` | ✅ | SCEN |
| `wbscriptfragmentsinfocounter` | ✅ | INFO |
| `wbscriptfragmentspackcounter` | ✅ | PACK |
| `wbscriptfragmentsscenecounter` | ✅ | SCEN |
| `wbscriptobjformatdecider` | ✅ | ACHR, ACTI, ALCH, AMMO, APPA, ARMO, BOOK, CONT, DOOR, EXPL, FLOR, FURN, INFO, INGR, KEYM, LIGH, MGEF, MISC, NPC_, PACK, PARW, PBAR, PBEA, PCON, PERK, PFLA, PGRE, PHZD, PMIS, QUST, REFR, SCEN, SCRL, TACT, TREE, WEAP |
| `wbscriptpropertydecider` | ✅ | ACHR, ACTI, ALCH, AMMO, APPA, ARMO, BOOK, CONT, DOOR, EXPL, FLOR, FURN, INFO, INGR, KEYM, LIGH, MGEF, MISC, NPC_, PACK, PARW, PBAR, PBEA, PCON, PERK, PFLA, PGRE, PHZD, PMIS, QUST, REFR, SCEN, SCRL, TACT, TREE, WEAP |
| `wbtypedecider` | ✅ | ACHR, FACT, PACK, REFR |
| `wbweathercloudcolorscounter` | ✅ | WTHR |

## AfterLoad

xEdit правит эти данные после чтения (миграции старых форматов). Мы их не применяем: запись пишется как была (ADR-0006).

- `wbacbslevelmultafterload` — NPC_
- `wbarmaafterload` — ARMA
- `wbarmoafterload` — ARMO
- `wbavifskillafterload` — AVIF
- `wbcellafterload` — CELL
- `wbdobjobjectsafterload` — DOBJ
- `wbefitafterload` — ALCH, ENCH, INGR, SCRL, SPEL
- `wblargerefsafterload` — WRLD
- `wblargerefsrnamafterload` — WRLD
- `wbmesgafterload` — MESG
- `wbnavinavmeshinfosafterload` — NAVI
- `wbpackdataboolafterload` — PACK
- `wbpackdateafterload` — PACK
- `wbperknumranksafterload` — PERK
- `wbraceafterload` — RACE
- `wbrefrafterload` — REFR
- `wbrpldafterload` — REGN
- `wbscrollcastafterload` — SCRL
- `wbscrolltypeafterload` — SCRL
- `wbweapafterload` — WEAP
- `wbworldafterload` — WRLD

## Коллбэки показа

Только показ и правка в xEdit, на байты не влияют; переводятся по мере надобности UI.

`<анонимная функция wbDefinitionsCommon.pas:2404>`, `<анонимная функция wbDefinitionsCommon.pas:9304>`, `<анонимная функция wbDefinitionsCommon.pas:9344>`, `<анонимная функция wbDefinitionsTES5.pas:4798>`, `<анонимная функция wbDefinitionsTES5.pas:6082>`, `<анонимная функция wbDefinitionsTES5.pas:6118>`, `<анонимная функция wbDefinitionsTES5.pas:7619>`, `<анонимная функция wbDefinitionsTES5.pas:9784>`, `conditioneventtoint`, `conditioneventtostr`, `epfdactorvaluetoint`, `epfdactorvaluetostr`, `wbacbsflagstostr`, `wbacbslevelmultafterset`, `wbachrtostr`, `wbaliastoint`, `wbbookdataflagsafterset`, `wbbookteachesdontshow`, `wbcelladdinfo`, `wbcelldataafterset`, `wbcellexteriordontshow`, `wbcellgridisremovable`, `wbcellinteriordontshow`, `wbcelllightingisremovable`, `wbcellregionfilter`, `wbcellregiontostr`, `wbcellxclwgetconflictpriority`, `wbclmtmoonsphaselength`, `wbclmttime`, `wbconditionaliastostr`, `wbconditionfunctiontoint`, `wbconditionfunctiontostr`, `wbconditionownertostr`, `wbconditionqueststagetostr`, `wbconditionrunonafterset`, `wbconditionstringtoint`, `wbconditionstringtostr`, `wbconditiontostr`, `wbconditiontypeafterset`, `wbconditiontypetoint`, `wbconditiontypetostr`, `wbdialaddinfo`, `wbdialquesttostr`, `wbdlbraddinfo`, `wbfactionrelationtostr`, `wbfilehashcallback`, `wbflagnavmeshboundingboxdontshow`, `wbflagnavmeshfilterdontshow`, `wbflagnavmeshgrounddontshow`, `wbflagpartialformdontshow`, `wbflstedidafterset`, `wbflstlnamissorted`, `wbfolderhashcallback`, `wbgmstedidafterset`, `wbhideffff`, `wbinfoaddinfo`, `wbinfopnamafterset`, `wbinforesponsefilenametostr`, `wblandaddinfo`, `wblandnormalsgetcp`, `wblandtexturetostr`, `wblctncelldontshow`, `wblctnuniquenpctostr`, `wblighcarrydontshow`, `wblighdataflagsafterset`, `wblighfalloffdontshow`, `wblighflickerdontshow`, `wblighshadowspotdontshow`, `wbmesgdnamafterset`, `wbmesgtnamdontshow`, `wbmessagetnamisremovable`, `wbmodelinfodontshow`, `wbmodelinfogetcp`, `wbnavmaddinfo`, `wbnavmedgelinksgetcp`, `wbnevershow`, `wbnextobjectidtoint`, `wbnextobjectidtostring`, `wbnpcpackagetostr`, `wbnpctemplatetostr`, `wbpackagelocationaliastostr`, `wbpackagepsdtmonthvaluetoint`, `wbpackagepsdtmonthvaluetostr`, `wbpackdatainputtypeafterset`, `wbpackdateafterset`, `wbpacktemplatedontshow`, `wbperkdataqueststagetostr`, `wbperknumranksafterset`, `wbperkprketypeafterset`, `wbperkrankinttostr`, `wbperkrankstrtoint`, `wbperkranktostr`, `wbplacedaddinfo`, `wbquestaliastostr`, `wbquestexternalaliastostr`, `wbqueststagetoint`, `wbqustaliastostr`, `wbqusteventtostr`, `wbqustuniqueactorfilter`, `wbqustuniqueactortostr`, `wbrefrnavmeshtriangletostr`, `wbrefrpersistloctostr`, `wbrefrradiustostr`, `wbrefrteleportfilter`, `wbrefrteleporttostr`, `wbregngrassdontshow`, `wbregnlanddontshow`, `wbregnmapdontshow`, `wbregnobjectsdontshow`, `wbregnsounddontshow`, `wbregnweatherdontshow`, `wbrgbatostr`, `wbscenaddinfo`, `wbscenaliaslinksto`, `wbsceneactiontypeafterset`, `wbscenealiastostr`, `wbscriptobjectaliaslinksto`, `wbscriptobjectaliastostr`, `wbscriptpropertytypeafterset`, `wbstringtoint`, `wbstrtoint`, `wbtintlayertostr`, `wbtostringfromlinkstomainrecordname`, `wbtrianglelinksto`, `wbupdatesameparentunions`, `wbvec3tostr`, `wbvmadobjectfilter`, `wbweathercloudspeedtoint`, `wbweathercloudspeedtostr`, `wbworldafterset`, `wbworldclimateisremovable`, `wbworldlanddataisremovable`, `wbworldloddataisremovable`, `wbworldmapdataisremovable`, `wbworldwaterisremovable`, `wbworldxwemdontshow`

## Define

Не выполнено операторов `Define`: 120 (`AddGroupOrder`, `ReferenceRecord` — не относятся к схеме записей).

## Возможности игры

`Capabilities` для gmSSE — вычислены из `TwbGameDef.ComputeCapabilities` (без настроек пользователя): `gclightplugins`, `gclargereferencelod`, `gcorderfrompluginstxt`, `gcmastersloadfirst`, `gcarchiveprivateini`, `gcformidinrecordheader`, `gcmasterslotsinformid`, `gcformversioninrecordheader`, `gcheadernextobjectid`, `gccompressedrecords`, `gchardcodedplayerref`, `gcdeletedrecordkeepsbaserecord`, `gcworkbenchrecipes`, `gcnpcrelationships`, `gcquestscenesanddialogue`, `gcconditionwrapsctda`, `gcboolgamesettings`, `gcmasterflagfromextension`, `gcresourcekeycrc32noextension`, `gcweatherextendedcolors`, `gcweatherfogpower`, `gcweatherfogmax`, `gcvwdintemporary`, `gccansortinfo`, `gcoffsetdataperfile`.
