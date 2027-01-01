/* Kve — translations. French is the key: a string missing from the dictionary stays in French. */
"use strict";

let LANG = "fr";
const LANGS = { fr: "Français", en: "English" };

const EN = {
  // Navigation and headers
  "Accueil": "Home", "Cave": "Cellar", "Vins": "Wines", "Carnet": "Journal", "Ajouter un vin": "Add a wine",
  "Réglages": "Settings", "Configurer la cave": "Set up the cellar",
  "Bonne nuit": "Good night", "Bonjour": "Hello", "Bonsoir": "Good evening", "Ma cave": "My cellar",
  "La cave": "The cellar", "Les vins": "The wines", "Le carnet": "The journal",

  // Colours and maturity
  "Rouge": "Red", "Blanc": "White", "Rosé": "Rosé", "Effervescent": "Sparkling", "Liquoreux": "Sweet", "Muté": "Fortified",
  "Patience": "Wait", "Prête": "Ready", "Apogée": "Peak", "À boire vite": "Drink soon", "Passée ?": "Past?",
  "Garde inconnue": "Unknown window", "À attendre": "Wait", "Passée": "Past", "?": "?",

  // Home
  "bouteille": "bottle", "bouteilles": "bottles", "Année": "Year", "Voir ces vins": "See these wines", "À boire avant {y}": "Drink before {y}", "Leur fenêtre de garde se ferme avant.": "Their drinking window closes before then.", "Aucune bouteille prête cette année-là.": "No bottle ready that year.", "prête à boire en": "ready to drink in", "prêtes à boire en": "ready to drink in", "À leur apogée : {l}": "At their peak: {l}", "Aucun vin à son apogée cette année-là.": "No wine at its peak that year.", "référence": "wine", "références": "wines",
  "valeur estimée": "estimated value", "prix d'achat": "purchase price", "Ta cave est vide": "Your cellar is empty",
  "Scanne l'étiquette de ta première bouteille": "Scan the label of your first bottle",
  "Ajoute ta première bouteille": "Add your first bottle", "avec le bouton": "with the button",
  "Scanner une étiquette": "Scan a label", "Saisir à la main": "Enter manually",
  "Qu'est-ce qu'on mange ?": "What's for dinner?",
  "L'IA choisit dans <i>ta</i> cave, de préférence ce qui est à son apogée.": "The AI picks from <i>your</i> cellar, preferably what's at its peak.",
  "Magret, raclette, sushis…": "Duck breast, raclette, sushi…", "Accorder": "Pair",
  "À boire en priorité": "Drink first", "vin": "wine", "vins": "wines",
  "Rien d'urgent : aucune bouteille à son apogée ou en fin de garde.": "Nothing urgent: no bottle at its peak or nearing the end of its window.",
  "Bientôt prêtes": "Ready soon", "dès {y}": "from {y}", "encore {n} an": "{n} more year", "encore {n} ans": "{n} more years",
  "Répartition": "Breakdown", "Autre": "Other", "jusqu'à {y}": "until {y}",
  "Aucun vin de la cave ne convient vraiment.": "No wine in the cellar really fits.",
  "L'IA parcourt ta cave… (~15 s)": "The AI is going through your cellar… (~15 s)",

  // Cellar map
  "Toutes": "All", "Prêtes": "Ready", "places": "slots", "Touche la nouvelle place de « {w} »": "Tap the new slot for “{w}”",
  "Annuler": "Cancel", "Fermer": "Close",
  "Quelle bouteille ?": "Which bottle?", "Sans note": "Not rated", "À ranger ({n})": "To place ({n})", "Ranger automatiquement": "Place automatically",
  "Touche une bouteille puis sa place.": "Tap a bottle, then its slot.", "Place {s} vide": "Empty slot {s}",
  "Bouteilles rangées": "Bottles placed", "Bouteilles échangées": "Bottles swapped", "Bouteille déplacée": "Bottle moved",

  // List
  "Tous": "All", "Prêts": "Ready", "Domaine, appellation, cépage, millésime…": "Producer, appellation, grape, vintage…",
  "Les casiers et les clayettes se règlent depuis la page de la cave, avec un aperçu en direct.": "Racks and shelves are set up from the cellar page, with a live preview.",
  "Données": "Data", "{l} : moins": "{l}: fewer", "{l} : plus": "{l}: more", "Supprimer la zone": "Delete the zone",
  "{n} bouteille(s) iront dans « À ranger ».": "{n} bottle(s) will go to “To place”.", "{p} places, {b} occupées": "{p} places, {b} taken",
  "Aucune zone pour l'instant.": "No zone yet.",
  "Membre du foyer": "Household member", "Ajouter une photo": "Add a photo", "Changer la photo": "Change the photo",
  "Retirer": "Remove", "Photo enregistrée": "Photo saved", "Image illisible": "Unreadable image",
  "Inclure les vins terminés": "Include finished", "Par urgence": "By urgency", "Par millésime": "By vintage", "Ajout récent": "Recently added",
  // Taste profile
  "Ce que tu aimes": "What you like", "Ajuster": "Adjust", 
  "Pas encore de profil. Note tes prochaines bouteilles, ou réponds à trois questions pour commencer.": "No profile yet. Rate your next bottles, or answer three questions to get started.",
  "Trois questions": "Three questions", "Régions": "Regions", "Appellations": "Appellations",
  "Tu aimes aussi": "You also like", "Tu aimes": "You like",
  "D'après tes réponses. Note tes prochaines bouteilles pour l'affiner.": "Based on your answers. Rate your next bottles to refine it.", "Couleurs": "Colours", "Tu évites": "You avoid", "Budget": "Budget", "Envie": "Mood",
  "Coups de cœur": "Favourites", "jusqu'à {m} la bouteille": "up to {m} a bottle", "{a} en général, jusqu'à {b}": "usually {a}, up to {b}",
  "plutôt aventureux": "rather adventurous", "plutôt classique": "rather classic",
  "D'après tes {n} dégustations notées.": "Based on your {n} rated tastings.",
  "D'après ta cave. Note tes prochaines bouteilles pour l'affiner.": "Based on your cellar. Rate your next bottles to refine it.",
  "Ajuster mon profil": "Adjust my profile", "Le carnet fait le reste : chaque bouteille notée affine le profil.": "The journal does the rest: every rated bottle refines the profile.",
  "Couleurs préférées": "Favourite colours", "Budget par bouteille ({c})": "Budget per bottle ({c})", "Sans limite": "No limit",
  "Plutôt…": "Rather…", "Classique": "Classic", "Aventureux": "Adventurous", "J'aime (appellations, cépages, régions)": "I like (appellations, grapes, regions)", "Syrah, Jura, Champagne": "Syrah, Jura, Champagne",
  "J'évite": "I avoid", "Sauvignon blanc, vins boisés": "Sauvignon blanc, oaky wines", "Profil enregistré": "Profile saved",
  // Shopping list
  "À acheter": "To buy", "Nouvelle liste": "New list", "Me proposer des vins": "Suggest wines",
  "Six vins à acheter, choisis d'après ce que tu aimes. Un seul appel à l'IA, seulement quand tu le demandes.": "Six wines to buy, chosen from what you like. A single AI call, only when you ask.",
  "Liste du {d}": "List of {d}", "Les prix et les fenêtres de garde sont des estimations de l'IA.": "Prices and drinking windows are the AI's estimates.",
  "valeur sûre": "safe bet", "découverte": "discovery", "pour la garde": "for ageing", "env. {p}": "approx. {p}", "à boire {a}–{b}": "drink {a}–{b}",
  "Selon mes goûts": "Matching my taste", "Découverte": "Discovery", "un peu": "a little", "franchement": "clearly", "totalement": "completely",
  "Un peu": "A little", "Franchement": "Clearly", "Totalement": "Completely", "nouveautés": "new releases",
  "L'IA part de ton profil et de ta cave, et propose six vins à acheter.": "The AI starts from your profile and your cellar, and suggests six wines to buy.",
  "Jusqu'où sortir de mes habitudes": "How far from my habits", "Nouveautés (cuvées récentes, vérifiées sur le web)": "New releases (recent wines, checked on the web)",
  "Proposer six vins": "Suggest six wines", "Voir le vin": "See the wine", "Listes précédentes": "Earlier lists", "Remplacer les {n} vins écartés": "Replace the {n} rejected wines", "Remplacer le vin écarté": "Replace the rejected wine", "Réessayer": "Try again", "Copier": "Copy", "Copié": "Copied", "Partager la fiche": "Share this wine", "Copier la fiche": "Copy this wine", "Fiche copiée": "Wine copied", "Cépages : {g}": "Grapes: {g}", "À boire de {a} à {b}": "Drink from {a} to {b}", "Ma note : {n}/20": "My rating: {n}/20", "Sélectionne le texte et copie-le": "Select the text and copy it", "{a} sur {b} achetés": "{a} of {b} bought", "Partager la liste": "Share the list", "Copier la liste": "Copy the list", "Liste copiée": "List copied", "Pas pour moi": "Not for me", "Sommelier : {w}": "Sommelier: {w}", "Je regarde ton carnet…": "Looking through your journal…",
  // Minimum stock
  "{w}, prêts à boire": "{w}, ready to drink", "Stock minimum": "Minimum stock", "Modifier la règle": "Edit the rule", "Nouvelle règle": "New rule",
  "Kve te prévient sur l'accueil quand la cave passe en dessous.": "Kve tells you on the home page when the cellar falls below.",
  "Chablis": "Chablis", "Bourgogne": "Burgundy", "Seulement les bouteilles prêtes à boire": "Only bottles ready to drink",
  "Garder au moins": "Keep at least", "Moins": "Fewer", "Plus": "More", "Supprimer la règle": "Delete the rule",
  "Choisis au moins une couleur, une appellation ou une région": "Pick at least a colour, an appellation or a region",
  "Règle enregistrée": "Rule saved", "Règle supprimée": "Rule deleted", "À racheter": "To restock", "garder au moins {n}": "keep at least {n}",
  "{a} sur {b}": "{a} of {b}", "en cave": "in the cellar", "Stock minimum : {n}": "Minimum stock: {n}", "à racheter": "to restock",
  "Garder un stock minimum": "Keep a minimum stock",
  "Ce que tu veux toujours avoir en cave. Quand il en manque, l'accueil te le dit.": "What you always want in the cellar. When something runs short, the home page tells you.",
  "Ajouter une règle": "Add a rule",
  "Des vins proches de ce que tu aimes déjà.": "Wines close to what you already like.",
  "Des vins qui sortent de tes habitudes, choisis à partir de ce que tu aimes.": "Wines off your beaten track, chosen from what you like.",
  "Par nom": "By name", "Par note": "By rating", "Aucun vin ne correspond.": "No matching wine.", "Aucun vin pour l'instant.": "No wines yet.",
  "btl": "btl", "Vin sans nom": "Unnamed wine", "NM": "NV",

  // Wine page
  "Ce vin n'existe plus.": "This wine no longer exists.", "Encore {n} an de patience.": "{n} more year to wait.",
  "Encore {n} ans de patience.": "{n} more years to wait.", "Prêt à boire, sans urgence.": "Ready to drink, no rush.",
  "À son apogée : c'est le moment.": "At its peak: now is the time.", "À boire avant fin {y}.": "Drink before the end of {y}.",
  "Fenêtre dépassée : à ouvrir sans tarder.": "Window passed: open it soon.", "Étiquette": "Label", "Non millésimé": "Non-vintage",
  "Fenêtre de garde": "Drinking window", "estimée par l'IA": "estimated by AI", "saisie": "entered", "règle générale": "general rule",
  "Boire de <b>{a}</b> à <b>{b}</b>.": "Drink from <b>{a}</b> to <b>{b}</b>.", "Domaine": "Producer", "Appellation": "Appellation",
  "Région": "Region", "Cépages": "Grapes", "Format": "Size", "Prix": "Price", "Acheté": "Bought", "Notes": "Notes",
  "Dans la cave": "In the cellar", "À ranger": "To place", "Plus aucune bouteille en cave.": "No bottles left in the cellar.",
  "Ouvrir une bouteille": "Open a bottle", "Bouteilles": "Bottles", "Modifier": "Edit", "Dégustations": "Tastings",
  "Pas encore goûté. Tes notes apparaîtront ici à chaque bouteille ouverte.": "Not tasted yet. Your notes will show up here for each bottle opened.",
  "Supprimer ce vin": "Delete this wine",
  "Vin supprimé": "Wine deleted", "Pas de fenêtre de garde renseignée.": "No drinking window set.",
  "Fenêtre de garde {a} à {b}": "Drinking window {a} to {b}", "apogée {y}": "peak {y}", "aujourd'hui": "today",

  // Journal
  "ouverte": "opened", "ouvertes": "opened", "note moyenne": "average rating", "coup de cœur": "favourite", "Rien encore": "Nothing yet",
  "Quand tu ouvres une bouteille, note-la ici : date, note, plat, impressions.": "When you open a bottle, note it here: date, rating, dish, impressions.",

  // Settings
  "Une zone = un casier (grille) ou une cave électrique (clayettes). Les places sont nommées A1, A2… (ligne, colonne).": "A zone is a rack (grid) or a wine fridge (shelves). Slots are named A1, A2… (row, column).",
  "Nom": "Name", "Casier (grille)": "Rack (grid)", "Clayettes": "Shelves", "Lignes": "Rows", "Bouteilles par clayette": "Bottles per shelf",
  "Colonnes": "Columns", "Enregistrer": "Save", "Supprimer": "Delete", "Ajouter une zone": "Add a zone",
  "Exporter la cave (CSV, tableur)": "Export the cellar (CSV, spreadsheet)", "Exporter toutes les données (JSON)": "Export all data (JSON)", "Importer un fichier": "Import a file", "Import : CSV, CellarTracker, Vivino ou export Kve.": "Import: CSV, CellarTracker, Vivino or a Kve export.",
  "« {z} » enregistrée": "“{z}” saved",
  "Cave électrique": "Wine fridge", "Zone ajoutée": "Zone added", "Langue": "Language",
  "IA désactivée": "AI disabled",
  "Corrige la configuration (docker-compose.yml ou variables d'environnement), puis redémarre Kve.": "Fix the configuration (docker-compose.yml or environment variables), then restart Kve.",

  // Sign-in and accounts
  "Bienvenue": "Welcome", "Connexion": "Sign in",
  "Crée le compte administrateur de ta cave. Tu pourras ensuite ajouter les autres membres du foyer dans les réglages.": "Create your cellar's admin account. You can add the rest of your household in the settings afterwards.",
  "Connecte-toi pour ouvrir ta cave.": "Sign in to open your cellar.", "Nom d'utilisateur": "Username", "Mot de passe": "Password",
  "Créer le compte": "Create account", "Se connecter": "Sign in", "Compte": "Account",
  "Mot de passe actuel": "Current password", "Nouveau mot de passe": "New password",
  "Changer le mot de passe": "Change password", "Se déconnecter": "Sign out", "Membres du foyer": "Household members",
  "Chargement…": "Loading…", "Administrateur": "Admin", "Ajouter un membre": "Add a member", "admin": "admin", "toi": "you",
  "Membre ajouté": "Member added",
  "Mot de passe changé": "Password changed",

  // Import
  "Domaine / producteur": "Producer", "Cuvée": "Wine name", "Millésime": "Vintage", "Couleur": "Colour", "Pays": "Country",
  "Contenance": "Bottle size", "Quantité en cave": "Quantity in cellar", "Boire à partir de": "Drink from", "Boire jusqu'à": "Drink until",
  "Acheté chez": "Bought from", "Fichier JSON illisible": "Unreadable JSON file",
  "Ajouter à ta cave les {n} vins de cet export ?": "Add the {n} wines from this export to your cellar?",
  "{w} vins et {b} bouteilles importés": "{w} wines and {b} bottles imported", "Aucune ligne trouvée dans ce fichier": "No rows found in this file",
  "Import": "Import", "ligne": "row", "lignes": "rows",
  "Associe chaque information à une colonne du fichier (les colonnes connues sont déjà choisies).": "Match each field to a column of the file (known columns are already selected).",
  "— ignorer —": "— skip —", "Importer": "Import",
  "{w} vins et {b} bouteilles seront ajoutés. Les lignes sans domaine, cuvée ni appellation sont ignorées.": "{w} wines and {b} bottles will be added. Rows with no producer, wine name or appellation are skipped.",

  // Bottle, tasting, adding
  "Ouvrir cette bouteille": "Open this bottle", "Déplacer": "Move", "Voir la fiche": "View wine", "Retirer de sa place (à ranger)": "Remove from its slot (to place)",
  "Impressions": "Impressions", "Nez, bouche, finale, évolution…": "Nose, palate, finish, development…", "Plat": "Dish", "Côte de bœuf": "Rib steak",
  "Occasion": "Occasion", "Dîner entre amis": "Dinner with friends", "Date": "Date", "Offerte (pas de dégustation)": "Given away (no tasting)",
  "Valider": "Confirm", "Bouteille offerte 🎁": "Bottle given away 🎁", "Santé ! 🍷 Ajoutée au carnet": "Cheers! 🍷 Added to the journal",
  "Ajouter des bouteilles": "Add bottles", "Nombre": "Number", "Ranger automatiquement dans les places libres": "Place automatically in free slots",
  "Ajouter": "Add", "{n} bouteille ajoutée": "{n} bottle added", "{n} bouteilles ajoutées": "{n} bottles added",

  // Drink now
  "Une bouteille": "One bottle",
  "Je la range dans ma cave": "I'm putting it in my cellar",
  "À déguster": "Drinking now",
  "Je la bois maintenant et je la note": "I'm drinking it now and rating it",
  "Sans photo, pour ma cave": "No photo, for my cellar",
  "L'IA lit l'étiquette sur ta photo. Tu vérifies avant d'enregistrer.": "The AI reads the label in your photo. You check before saving.",
  "Corriger la fiche": "Correct the details",
  "Ajouter au carnet": "Add to the journal",
  "L'IA lit l'étiquette (~20 s). Tu peux déjà noter.": "The AI is reading the label (~20 s). You can start rating.",
  "Quel vin ?": "Which wine?",
  "Tu connais déjà ce vin : la note ira sur sa fiche.": "You already know this wine: the note will go on its page.",
  "Elle vient de ma cave": "It comes from my cellar",

  // Correcting a tasting
  "Modifier la dégustation": "Edit the tasting", "Supprimer la dégustation": "Delete the tasting",
  "Dégustation mise à jour": "Tasting updated", "Dégustation supprimée": "Tasting deleted",
  "Supprimer cette dégustation ?": "Delete this tasting?", "La bouteille ne reviendra pas en cave.": "The bottle will not go back to the cellar.",

  // Several bottles
  "Plusieurs bouteilles": "Several bottles",
  "J'enchaîne les photos, je range à la fin": "One photo after another, put away at the end",
  "Reprendre la série en cours": "Resume the current batch",
  "Vérifier la fiche": "Check the details",
  "Même vin : {n} bouteilles": "Same wine: {n} bottles",
  "En attente": "Waiting",
  "À compléter": "To fill in",
  "L'étiquette n'a pas pu être lue.": "The label could not be read.",
  "Photo pas envoyée": "Photo not sent", "Touche pour réessayer.": "Tap to try again.",
  "déjà dans ta cave": "already in your cellar",
  "Photographie tes étiquettes à la suite. Tu vérifies et tu ranges tout à la fin.": "Take photos of your labels one after another. You check and put everything away at the end.",
  "Ajouter des photos": "Add photos",
  "Photo suivante": "Next photo",
  "Galerie": "Gallery",
  "Ranger {n} bouteille": "Put away {n} bottle",
  "Ranger {n} bouteilles": "Put away {n} bottles",
  "Retirer cette bouteille de la série ?": "Remove this bottle from the batch?",
  "liste « wines » invalide": "invalid “wines” list",

  // Duplicates
  "Une autre fiche décrit le même vin.": "Another page describes the same wine.", "{n} autres fiches décrivent le même vin.": "{n} other pages describe the same wine.",
  "Fusionner les fiches": "Merge the pages", "Fiches fusionnées": "Pages merged",
  "ces deux fiches ne sont pas le même vin": "these two pages are not the same wine",

  // Confirmations
  "Fermer sans enregistrer ?": "Close without saving?",
  "Ce que tu as saisi sera perdu.": "What you typed will be lost.",
  "Supprimer « {w} » ?": "Delete “{w}”?",
  "Ses bouteilles et ses dégustations seront supprimées aussi.": "Its bottles and tastings will be deleted too.",
  "Réduire cette zone ?": "Shrink this zone?",
  "{n} bouteille(s) sortiront de la zone et iront dans « À ranger ».": "{n} bottle(s) will leave the zone and go to “To place”.",
  "Réduire": "Shrink",
  "Supprimer cette zone ?": "Delete this zone?",
  "Ses bouteilles iront dans « À ranger ».": "Its bottles will go to “To place”.",
  "Supprimer ce membre ?": "Delete this member?",
  "Il sera déconnecté.": "They will be signed out.",
  "Fusionner ces {n} fiches ?": "Merge these {n} pages?",
  "Tout ira sur une seule fiche. Les bouteilles gardent leur place et les dégustations sont conservées. C'est définitif.": "Everything goes on one page. Bottles keep their slots and tastings are kept. This cannot be undone.",
  "Fusionner": "Merge",

  // Wine form
  "Nouveau vin": "New wine", "Ajouter à la cave": "Add to cellar", "Lire l'étiquette": "Read the label",
  "Touche la photo pour la changer.": "Tap the photo to change it.", "Lecture en cours…": "Reading…",
  "Photographie l'étiquette (facultatif).": "Take a photo of the label (optional).", "Domaine / Château": "Producer / Château",
  "Garde": "Drinking window", "Suggestion": "Suggest", "Dès": "From", "Jusqu'à": "Until", "Achat": "Purchase", "Prix ({c} / btl)": "Price ({c} / btl)",
  "Où": "Where", "Quand": "When", "Conseil du caviste, occasion prévue…": "Merchant's advice, planned occasion…",
  "Nombre de bouteilles": "Number of bottles", "Place": "Slot", "Automatique": "Automatic",
  "avec les mêmes bouteilles": "with the same bottles", "à côté de tes {x}": "next to your {x}", "Plus de place libre": "No free slot left",
  "avec tes rouges": "with your reds", "avec tes blancs": "with your whites", "avec tes rosés": "with your rosés",
  "avec tes effervescents": "with your sparkling wines", "avec tes liquoreux": "with your sweet wines", "avec tes mutés": "with your fortified wines",
  "Touche une place libre.": "Tap a free slot.", "Touche une place libre par bouteille.": "Tap one free slot per bottle.",
  "Les autres seront rangées automatiquement.": "The others will be placed automatically.", "Les autres iront dans « À ranger ».": "The others will go to “To place”.",
  "cette place n'est plus libre": "this slot is no longer free",
  "L'IA peut pré-remplir la fiche (1 appel).": "The AI can pre-fill the form (1 call).", "Lecture…": "Reading…",
  "L'IA lit l'étiquette et estime la garde… (~20 s)": "The AI is reading the label and estimating the window… (~20 s)",
  "Fiche pré-remplie, vérifie avant d'enregistrer.": "Form pre-filled, check it before saving.", "Relire l'étiquette": "Read the label again",
  "Tu as déjà ce vin ({n} en cave). L'ajout ira sur sa fiche, sans la modifier.": "You already have this wine ({n} in the cellar). The bottles will go on its page, which stays as it is.",
  "Une nouvelle fiche sera créée.": "A new page will be created.", "Créer une fiche séparée": "Create a separate page", "Utiliser la fiche existante": "Use the existing page", "Ajouter à ce vin": "Add to this wine",
  "Envoi de la photo…": "Uploading photo…", "Donne au moins un domaine, une cuvée ou une appellation": "Give at least a producer, wine name or appellation",
  "Fiche mise à jour": "Wine updated",
  "Kve injoignable": "Kve unreachable", "Le serveur ne répond pas. Vérifie que Kve tourne et que tu es sur le bon réseau.": "The server is not answering. Check that Kve is running and that you are on the right network.", "Réessayer": "Try again", "Rechercher un vin": "Search wines", "Trier": "Sort", "Note sur 20": "Rating out of 20",
  "Importer une photo": "Upload a photo", "Scanner": "Scan",
  "Ajoute une photo de l'étiquette (facultatif) : clique, colle ou glisse une image.": "Add a photo of the label (optional): click, paste or drop an image.",
  "Astuce : tu peux aussi coller (⌘V / Ctrl+V) ou glisser une image d'étiquette n'importe où dans Kve.": "Tip: you can also paste (⌘V / Ctrl+V) or drop a label image anywhere in Kve.", "37,5 cl": "37.5 cl", "Magnum 1,5 L": "Magnum 1.5 L", "Jéroboam 3 L": "Jeroboam 3 L",

  // Guided tidy-up
  "Remettre la cave en ordre": "Put the cellar in order", "Ta cave est en ordre": "Your cellar is in order", "Chaque bouteille est à sa place.": "Every bottle is in its place.",
  "bouteille à déplacer": "bottle to move", "bouteilles à déplacer": "bottles to move", "Aucune ne bouge tant que tu ne commences pas.": "None moves until you start.", "Rien à déplacer : elle est déjà en ordre.": "Nothing to move: it is already in order.", "Avant": "Before", "Après": "After",
  "Chaque bouteille reste dans sa zone. Les prochaines que tu ajoutes suivront le même rangement.": "Each bottle stays in its zone. The next ones you add will follow the same order.",
  "Rangement de cette zone": "How this zone is sorted", "Par ressemblance": "By likeness", "Quand la boire": "When to drink it", "Tu choisis les critères et leur ordre.": "You choose the criteria and their order.",
  "les plus pressées d'abord, celles qui attendent à la fin": "the most urgent first, those to keep last", "rouges, rosés, blancs, bulles, liquoreux, puis mutés": "red, rosé, white, sparkling, sweet, then fortified",
  "par ordre alphabétique": "in alphabetical order", "du plus vieux au plus jeune": "from the oldest to the youngest",
  "Kve met côte à côte les vins proches : le même vin d'abord, puis la couleur, la garde et la région. Les rouges et les blancs partent chacun d'un bout.": "Kve puts close wines side by side: the same wine first, then the colour, the drinking window and the region. Reds and whites start from opposite ends.",
  "Ce qu'il faut ouvrir bientôt est en haut à gauche, ce qui doit attendre est en bas. Ensuite par couleur, puis par région.": "What to open soon is at the top left, what must wait is at the bottom. Then by colour, then by region.",
  "Les rouges, puis les rosés, les blancs, les bulles… Dans chaque couleur, par région, puis par domaine.": "Reds, then rosés, whites, sparkling… Within each colour, by region, then by producer.",
  "Une région après l'autre. Dans chaque région, par domaine, puis les plus pressées d'abord.": "One region after the other. Within each region, by producer, then the most urgent first.", "À boire d'abord": "Drink first", "Par couleur": "By colour", "Par région": "By region", "Sur mesure": "Custom",
  "Domaine": "Producer", "critères de rangement invalides": "invalid sorting criteria",
  "Touche les critères dans l'ordre : le premier fait les groupes, le suivant range à l'intérieur.": "Tap the criteria in order: the first one makes the groups, the next one sorts inside them.", "Commencer": "Start", "Encore {n}": "{n} left", "Prends-la en {a}, pose-la en {b}.": "Take it from {a}, put it in {b}.",
  "« {w} », qui s'y trouve, va en {a}.": "“{w}”, which is there, goes to {a}.", "Tu peux toucher une autre bouteille pour commencer par elle.": "You can tap another bottle to start with it.",
  "C'est fait": "Done", "Continuer plus tard": "Continue later",

  // AI settings
  "IA": "AI", "Elle est activée : lecture des étiquettes, accords et sommelier.": "It is on: label reading, pairings and sommelier.",
  "Facultative : elle lit les étiquettes, propose des accords et des vins à acheter.": "Optional: it reads labels, suggests pairings and wines to buy.",
  "Configurée par le serveur (variables KVE_AI_…) : elle se change là-bas.": "Set up by the server (KVE_AI_… variables): change it there.", "Configurer l'IA": "Set up the AI",
  "Seul un administrateur peut la configurer.": "Only an administrator can set it up.", "Choisis de nouveau le fournisseur ci-dessous.": "Choose the provider again below.",
  "Aucune": "None", "Autre (compatible OpenAI)": "Other (OpenAI-compatible)", "Fournisseur": "Provider", "Adresse de l'API": "API address", "Clé de l'API": "API key", "Modèle": "Model", "Par défaut": "Default",
  "Utilise le programme claude installé à côté de Kve, connecté à ton compte.": "Uses the claude program installed next to Kve, signed in to your account.",
  "La clé se crée sur console.anthropic.com. Sans modèle, Kve prend celui par défaut.": "Create the key at console.anthropic.com. Without a model, Kve uses the default one.",
  "La clé se crée sur platform.deepseek.com.": "Create the key at platform.deepseek.com.",
  "Gratuit, sur ta machine. Sans Docker, remplace host.docker.internal par localhost.": "Free, on your machine. Without Docker, replace host.docker.internal with localhost.",
  "OpenRouter, Mistral… : l'adresse, le modèle et la clé donnés par le service.": "OpenRouter, Mistral…: the address, model and key given by the service.",
  "Enregistrée (…{k}). Vide : on la garde.": "Saved (…{k}). Leave empty to keep it.", "Pour lire les étiquettes, le modèle doit accepter les images.": "To read labels, the model must accept images.",
  "Une photo ou la liste de tes vins ne part vers le fournisseur que quand tu appuies sur un bouton.": "A photo or your wine list is sent to the provider only when you press a button.",
  "Tester (un petit appel)": "Test (one small call)", "Test en cours…": "Testing…", "L'IA répond": "The AI answers",
  "fournisseur d'IA inconnu": "unknown AI provider", "l'adresse doit commencer par http:// ou https://": "the address must start with http:// or https://", "il manque la clé de l'API": "the API key is missing",
  "il manque l'adresse de l'API": "the API address is missing", "il manque le nom du modèle": "the model name is missing", "l'IA est configurée par le serveur": "the AI is set up by the server",
  "Kve ne connaît pas cette adresse : indique-la dans KVE_BASE_URL, ou ouvre Kve par son adresse IP.": "Kve does not know this address: set it in KVE_BASE_URL, or open Kve by its IP address.",
  "année invalide": "invalid year", "fichier trop gros : importe-le en plusieurs fois": "file too big: import it in several parts",

  "Devise": "Currency", "Celle des prix que tu saisis. Quand tu en changes, Kve les convertit au taux du jour.": "The one of the prices you type. When you change it, Kve converts them at today's rate.", "taux invalide": "invalid rate",
  "Convertir tes prix en {c} ?": "Convert your prices to {c}?", "Taux du jour. Si tes montants sont déjà dans cette devise, vide le champ : ils ne changeront pas.": "Today's rate. If your amounts are already in this currency, empty the field: they will not change.", "Toujours depuis ta devise de référence : 1 {a} = {r} {b}.": "Always from your reference currency: 1 {a} = {r} {b}.",
  "Taux introuvable pour le moment : saisis-le, ou laisse vide pour garder les montants tels quels.": "No rate found for now: type it, or leave it empty to keep the amounts as they are.", "Changer": "Change", "1 {a} en {b}": "1 {a} in {b}", "devise invalide": "invalid currency",
  "Prix en magasin trouvé pour {a} vins sur {b}. Ils sont en euros : ils ne comptent pas dans la valeur de la cave.": "Shop price found for {a} of {b} wines. They are in euros, so they do not count in the value of the cellar.",

  // Shop prices
  "C'est le même vin ?": "Is it the same wine?", "{a} sur {b}": "{a} of {b}", "Dans ta cave": "In your cellar", "En magasin": "In the shop", "Oui": "Yes", "C'est tout vu": "All done",
  "Pour les « non », Kve cherche une autre page.": "For each “no”, Kve looks for another page.",
  "Prix en magasin": "Shop price", "Prix d'achat": "Purchase price", "Voir la page": "See the page", "Pas trouvé": "Not found", "Recherche en cours…": "Looking it up…",
  "relevé le {d}": "seen on {d}", "épuisé, dernier prix relevé le {d}": "sold out, last price seen on {d}",
  "C'est celui-ci ?": "Is it this one?", "Kve n'est pas sûr que ce soit ton vin.": "Kve is not sure this is your wine.", "Oui, c'est lui": "Yes, that's it", "Non": "No",
  "{n} vin à confirmer": "{n} wine to confirm", "{n} vins à confirmer": "{n} wines to confirm", "C'est noté": "Got it",
  "Chercher les prix": "Look up prices", "Encore {n} à chercher.": "{n} still to look up.",
  "Prix en magasin trouvé pour {a} vins sur {b}. Pour les autres : prix d'achat, s'il est connu.": "Shop price found for {a} of {b} wines. The others count at their purchase price, when known.",
  "Kve cherche le prix de tes vins sur wineandco.com, à chaque ajout puis chaque semaine. Seules les pages de tes vins sont consultées.": "Kve looks up your wines on wineandco.com, when you add one and then every week. Only the pages of your wines are opened.",

  // Server errors
  "non connecté": "not signed in", "réservé aux administrateurs": "admins only", "introuvable": "not found", "erreur interne": "internal error",
  "nom d'utilisateur ou mot de passe incorrect": "wrong username or password", "mot de passe actuel incorrect": "current password is wrong",
  "mot de passe trop court (8 caractères minimum)": "password too short (8 characters minimum)",
  "nom d'utilisateur requis (40 caractères max)": "username required (40 characters max)", "ce nom d'utilisateur existe déjà": "this username already exists",
  "impossible de supprimer son propre compte": "you can't delete your own account", "Trop de tentatives, réessaie dans une minute.": "Too many attempts, try again in a minute.",
  "L'IA n'est pas configurée.": "AI is not configured.", "Une demande à l'IA est déjà en cours.": "An AI request is already running.",
  "L'IA a mis trop de temps à répondre.": "The AI took too long to answer.", "Réponse de l'IA illisible.": "Unreadable AI answer.",
  "la cave est vide": "the cellar is empty", "plat vide": "empty dish", "photo inconnue": "unknown photo", "JPEG attendu": "JPEG expected",
  "emplacement invalide": "invalid slot", "requête trop grosse": "request too large",
};

/** Translates `fr` (with `{key}` replaced by `vars`). */
function t(fr, vars) {
  let s = (LANG === "en" && EN[fr]) || fr;
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? vars[k] : m));
  return s;
}
/** Singular or plural depending on the language (`n > 1` in French, `n !== 1` in English), then translates. */
function pl(n, one, many, vars) {
  const plural = LANG === "en" ? n !== 1 : n > 1;
  return t(plural ? many : one, { n, ...vars });
}
const LOCALE = () => (LANG === "en" ? "en-GB" : "fr-FR");

function setLang(lang) {
  LANG = LANGS[lang] ? lang : "fr";
  document.documentElement.lang = LANG;
  document.querySelectorAll("[data-i18n]").forEach((el) => (el.textContent = t(el.dataset.i18n)));
  document.querySelectorAll("[data-i18n-label]").forEach((el) => el.setAttribute("aria-label", t(el.dataset.i18nLabel)));
}
