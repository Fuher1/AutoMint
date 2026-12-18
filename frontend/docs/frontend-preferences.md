# Frontend preference and discovery boundaries

The header search should debounce username and bot-id queries, expose keyboard
navigation, and link only to validated profile/detail routes. Theme selection
should persist in local storage, default to the system preference, and apply at
the root provider so every page changes together.

Internationalization should start with a small message catalog and a second
locale, keeping landing-page strings out of components. All three features must
preserve wallet state while navigating and must expose loading, empty, and
error states.
