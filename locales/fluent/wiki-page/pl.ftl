### Wiki Page View

wiki-page-category = kategoria: { $category }

wiki-page-module-new-page-name = Nazwa nowej strony
wiki-page-module-search-all-query = Szukaj we wszystkich wiki
wiki-page-module-rate-disabled = Ocenianie jest wyłączone dla tej strony.

wiki-page-revision = wersja: { $revision }

wiki-page-last-edit = ostatnia edycja: { $date } ({ $days ->
  [0] dzisiaj
  [1] wczoraj
  *[other] { $days } dni temu
})

wiki-page-attributions = Autorstwo
wiki-page-attribution-kind =
  .author = Autor
  .rewrite = Autor przeróbki
  .translator = Tłumacz
  .maintainer = Opiekun

wiki-page-source = Źródło strony

wiki-page-view-source = Zobacz źródło

## Wiki page actions
wiki-page-action-append = Dopisz
wiki-page-action-edit-sections = Edytuj sekcje
wiki-page-action-edit-meta = Edytuj metatagi
wiki-page-action-watchers = Obserwujący
wiki-page-watchers-unimported = Lista obserwujących tę zaimportowaną stronę jest niedostępna, ponieważ ich subskrypcje nie zostały zaimportowane.
wiki-page-action-backlinks = Linki zwrotne
wiki-page-action-lock = Zablokuj stronę
wiki-page-action-rename-move = Przenieś

wiki-page-revision-history = Historia wersji strony

wiki-page-revision-filter =
  .show = Pokaż zmiany strony:
  .all = WSZYSTKIE
  .source = zmiany źródła
  .title = zmiany tytułu
  .move = zmiany nazwy strony
  .tags = zmiany tagów
  .meta = zmiany metadanych
  .files = zmiany plików
wiki-page-revision-perpage = Liczba wersji na stronę:
wiki-page-revision-update-list = Aktualizuj listę
wiki-page-revision-compare-versions = Porównaj wersje
wiki-page-revision-pager =
  .page = strona
  .of = z
  .previous = poprzednia
  .next = następna

wiki-page-revision-diff = Porównywanie wersji
  .from = Od wersji
  .to = Do wersji
  .compare = Porównaj
  .swap = Zamień
  .loading = Ładowanie porównania…
  .no-changes = Brak różnic.
  .unavailable = Nie ma dwóch wersji strony, które można porównać

wiki-page-revision-view-unavailable = Historyczna migawka strony jest niedostępna

wiki-page-revision-banner =
  .title = Wersja historyczna
  .page = Strona
  .close = Zamknij

wiki-page-revision-number = Wersja nr

wiki-page-revision-created-at = Czas edycji

wiki-page-revision-user = Użytkownik

wiki-page-revision-comments = Komentarze

wiki-page-revision-rollback = Przywróć

wiki-page-revision-edit-comment = Edytuj komentarz

wiki-page-revision-type = Typ
  .create = Utworzenie
  .regular = Edycja
  .move = Przeniesienie
  .delete = Usunięcie
  .rollback = Przywrócenie wersji
  .undelete = Przywrócenie
  .undo = Cofnięcie

### Wiki Page Vote

wiki-page-vote = Ocena strony
  .description = Oceń treść tej strony.
  .set = Oddaj głos
  .remove = Cofnij głos
  .list = Lista głosów
  .score = Ocena
  .like = Lubię to
  .dislike = Nie lubię tego
  .cancel = Cofnij mój głos
  .who-rated = Zobacz, kto ocenił tę stronę
  .user = Użytkownik
  .toast-set = Głos został oddany.
  .toast-remove = Głos został cofnięty.

### Wiki Page Edit

wiki-page-edit = Edytuj stronę
  .toast = Strona została zapisana.

wiki-page-append-content = Wikitekst do dopisania

wiki-page-create = Utwórz nową stronę

wiki-page-move = Przenieś stronę
  .new-slug = Nowy slug
  .toast = Strona została przeniesiona.

wiki-page-layout = Układ strony
  .default = Układ domyślny
  .wikidot = Wikidot (starszy)
  .wikijump = Wikijump
  .toast = Układ strony został zapisany.

wiki-page-meta-tag-name = Nazwa metatagu
wiki-page-meta-tag-content = Treść metatagu

wiki-page-delete = Usuń stronę
  .toast = Strona została usunięta.
  .consensus = Usunięcie tej wersji wymaga zgody wszystkich współautorów. Edycja strony lub zmiana informacji o autorstwie unieważnia zgody.
  .approvals = Liczba zgód
  .request = Złóż wniosek o usunięcie i wyraź zgodę
  .approve = Wyraź zgodę na usunięcie
  .withdraw = Wycofaj moją zgodę
  .reject = Odrzuć wniosek i anuluj go
  .ready = Wszyscy współautorzy wyrazili zgodę. Potwierdź, aby usunąć stronę.
  .override = Twoje uprawnienia pozwalają usunąć tę stronę bez zgody współautorów.
  .refresh = Odśwież stan zgód
  .failed = Nie udało się zaktualizować stanu zgód. Odśwież stronę i spróbuj ponownie.
  .message = Wiadomość do autorów

wiki-page-restore = Przywróć stronę
  .select = Wybierz stronę do przywrócenia
  .toast = Strona została przywrócona.

wiki-page-deleted = Usunięto: { $datetime }

### Wiki Page Files

wiki-page-file-no-files = Ta strona nie ma plików.

wiki-page-file-upload =
  .select = Wybierz plik:
  .name = Nazwa pliku:
  .toast = Plik został przesłany.

wiki-page-file-delete =
  .toast = Plik został usunięty.
  .confirmation = Usunąć ten plik?
  .filename = Plik
  .page = Strona

  .confirm = Potwierdź usunięcie

wiki-page-file-move-destination-page = Strona docelowa

wiki-page-file = Pliki strony
  .name = Nazwa pliku
  .created-at = Utworzono
  .updated-at = Zaktualizowano
  .mime = Typ pliku
  .size = Rozmiar pliku
  .page = Strona

wiki-page-file-list =
  .title = Pliki
  .total-files = Liczba plików:
  .total-size = Łączny rozmiar:
  .header-name = Nazwa pliku
  .header-type = Typ pliku
  .header-size = Rozmiar
  .info = Informacje
  .options = Opcje
  .rename = Zmień nazwę
  .move = Przenieś
  .delete = Usuń
  .history = Historia
  .edit-description = Edytuj opis
  .upload = Prześlij plik ze swojego komputera
wiki-page-file-info =
  .title = Informacje o pliku
  .name = Nazwa pliku:
  .url = Pełny adres URL pliku:
  .size = Rozmiar pliku:
  .mime = Typ MIME:
  .content-type = Typ treści:
  .uploaded-by = Przesłany przez:
  .upload-date = Data przesłania:
  .description = Opis:
  .no-description = Brak
  .unavailable = Niedostępne
  .close = Zamknij

wiki-page-file-description = Edytuj opis pliku
  .label = Opis pliku:
  .placeholder = Wprowadź opis tego pliku (pozostaw puste, aby wyczyścić)
  .toast = Zaktualizowano opis pliku.

wiki-page-file-history = Historia pliku

wiki-page-file-revision-type = Typ
  .create = Utworzenie
  .regular = Edycja
  .move = Przeniesienie
  .delete = Usunięcie
  .rollback = Przywrócenie wersji
  .undelete = Przywrócenie
  .undo = Cofnięcie

wiki-page-file-restore = Przywróć
  .new-page = Strona docelowa
  .new-name = Nowa nazwa pliku
  .toast = Plik został przywrócony.

wiki-page-file-mirror-readonly =
  .title = PERMISSION ERROR
  .lead-in = Uwaga:
  .message = Pliki na tej zaimportowanej stronie są tylko do odczytu.
  .extra-message = Strony lustrzane pokazują wykaz plików z witryny źródłowej. Poproś administratora witryny o zaktualizowanie tych plików przez import Wikidotu.

### Wiki page lock

wiki-page-lock = Zablokuj stronę
  .permission-only = Tylko uprawnieni
  .author-or-permission-only = Tylko uprawnieni/autorzy
  .permission-only-text = Edytować mogą wyłącznie administratorzy witryny, moderatorzy lub członkowie z uprawnieniem do pomijania blokad, użytkownicy z białej listy oraz użytkownicy z aktywnym tymczasowym zwolnieniem.
  .author-or-permission-only-text = Edytować mogą wyłącznie członkowie witryny będący autorami strony, administratorzy witryny, moderatorzy lub członkowie z uprawnieniem do pomijania blokad, użytkownicy z białej listy oraz użytkownicy z aktywnym tymczasowym zwolnieniem.
  .reason = Powód (opcjonalnie)
  .expires-at = (Opcjonalnie) ustaw datę automatycznego wygaśnięcia blokady:
  .override = Zastąp istniejącą blokadę
  .history = Historia blokad
  .history-type = Typ
  .history-user = Zablokowana przez
  .history-reason = Powód blokady
  .history-created = Utworzono
  .history-expires = Wygasa
  .history-status = Status
  .history-active = Aktywna
  .history-expired = Wygasła
  .history-removed = Usunięta
  .history-overridden = Zastąpiona
  .history-none = Ta strona nie ma historii blokad.
  .remove = Usuń
  .toast = Strona została zablokowana.
  .toast-remove = Blokada strony została usunięta.
  .toast-override = Blokada strony została zastąpiona.
  .whitelist = Dozwoleni edytorzy (biała lista)
  .whitelist-add = Dodaj użytkownika
  .whitelist-user = ID użytkownika
  .whitelist-none = Żaden użytkownik nie jest dozwolony dla tej blokady.
  .whitelist-toast = Biała lista blokady została zaktualizowana.
  .release = Tymczasowe zwolnienia
  .release-user = ID użytkownika
  .release-expires-at = Wygasa
  .release-reason = Powód (opcjonalnie)
  .release-grant = Przyznaj zwolnienie
  .release-revoke = Cofnij
  .release-none = Brak zwolnień dla tej blokady.
  .release-toast-grant = Przyznano tymczasowe zwolnienie.
  .release-toast-revoke = Cofnięto tymczasowe zwolnienie.
  .release-status-active = Aktywne
  .release-status-expired = Wygasłe
  .release-status-consumed = Wykorzystane
  .release-status-revoked = Cofnięte
  .release-history-user = Użytkownik
  .release-history-by = Przyznał(a)
  .release-history-expires = Wygasa
  .release-history-status = Status
  .release-history-reason = Powód
  .rating = Ocena
  .rating-status-enabled = Ocenianie tej strony jest włączone.
  .rating-status-disabled = Ocenianie tej strony jest wyłączone.
  .rating-disable = Wyłącz ocenianie
  .rating-enable = Włącz ocenianie
  .rating-toast-disabled = Wyłączono ocenianie strony.
  .rating-toast-enabled = Włączono ocenianie strony.
  .license = Licencja
  .license-status-inherited = Ta strona korzysta z licencji odziedziczonej z kategorii lub witryny.
  .license-status-custom = Ta strona korzysta z własnej licencji.
  .license-inherit = Dziedzicz z kategorii lub witryny
  .license-select = Licencja
  .license-other = Opis licencji
  .license-characters-left = Pozostało znaków: { $count }
  .license-save = Zapisz licencję
### Wiki page hold

wiki-page-hold = Wstrzymanie strony
  .active = Ta strona jest wstrzymana.
  .reason = Powód
  .creator = Wstrzymał(a)
  .created-at = Utworzono
  .place = Wstrzymaj stronę
  .lift = Zdejmij wstrzymanie
  .none = Ta strona nie ma aktywnego wstrzymania.
  .reason-placeholder = Wyjaśnij, dlaczego ta strona jest wstrzymana
  .history = Historia wstrzymań
  .history-status = Status
  .history-user = Wstrzymał(a)
  .history-created = Utworzono
  .history-lifted = Zdjęto
  .history-reason = Powód
  .history-status-active = Aktywne
  .history-status-lifted = Zdjęte
  .toast-create = Wstrzymanie strony zostało ustawione.
  .toast-lift = Wstrzymanie strony zostało zdjęte.

### Wiki page parents

wiki-page-parent = Strony nadrzędne
  .toast = Strony nadrzędne zostały zapisane.

### Wiki Page Children

wiki-page-children = Strony podrzędne
  .no-children = Ta strona nie ma stron podrzędnych.

### Blueprint page fallback strings

wiki-page-missing = Strona //{ $slug }//, do której chcesz uzyskać dostęp, nie istnieje.

wiki-page-private = + Treść prywatna

    Ten obszar witryny jest prywatny i nie masz do niego dostępu. Jeśli uważasz, że potrzebujesz dostępu do tego obszaru, skontaktuj się z administratorami witryny.

wiki-page-banned = + Twoje konto jest zbanowane

    Twoje konto jest obecnie zbanowane w tej witrynie, a jej ustawienia nie pozwalają zbanowanym użytkownikom przeglądać strony.

wiki-page-no-render = Treść nie została wyświetlona.

wiki-page-content-warning = Ostrzeżenie o treści: ta strona ma tag { $tags }.
wiki-page-content-warning-dismiss = Zamknij ostrzeżenie o treści

wiki-page-module-ban-search-user-label = Użytkownik
wiki-page-module-ban-search-submit = Sprawdź użytkownika
wiki-page-module-ban-search-description = Sprawdź, czy jeden użytkownik jest członkiem witryny, gościem albo jest zbanowany.
wiki-page-module-ban-search-member = Ten użytkownik jest członkiem witryny.
wiki-page-module-ban-search-guest = Ten użytkownik nie jest członkiem witryny.
wiki-page-module-ban-search-banned = Ten użytkownik jest zbanowany w tej witrynie.
wiki-page-module-ban-search-unavailable = Wyszukiwanie banów jest niedostępne w tej witrynie.
wiki-page-module-ban-search-rate-limited = Zbyt wiele wyszukań. Spróbuj ponownie za chwilę.
wiki-page-module-ban-search-sign-in = Zaloguj się, aby użyć wyszukiwania banów.
wiki-page-module-ban-search-invalid = Wpisz dokładnie jedną nazwę użytkownika.
wiki-page-missing-title = Ta strona jeszcze nie istnieje.
wiki-page-create-link = Utwórz stronę
wiki-page-no-title = (bez tytułu)
