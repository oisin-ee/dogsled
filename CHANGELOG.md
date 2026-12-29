# Changelog

All notable changes to this project are documented in this file.

## [0.57.25](https://github.com/oisin-ee/dogsled/compare/v0.57.24...v0.57.25) (2026-12-29)


### Bug Fixes

* **ask:** keep a lead and its open ask when Herdr restores its session in a new terminal ([#943](https://github.com/oisin-ee/dogsled/issues/943)) ([46505a2](https://github.com/oisin-ee/dogsled/commit/46505a28b5dc0197d9ff309938969b16e9e3051b))

## [0.57.24](https://github.com/oisin-ee/dogsled/compare/v0.57.23...v0.57.24) (2026-12-28)


### Bug Fixes

* **native:** keep the fleet switch's lock reason off the screen ([#941](https://github.com/oisin-ee/dogsled/issues/941)) ([eea548a](https://github.com/oisin-ee/dogsled/commit/eea548aab0133b76322fa8019d55cc95a8d8e2a2))

## [0.57.23](https://github.com/oisin-ee/dogsled/compare/v0.57.22...v0.57.23) (2026-12-25)


### Bug Fixes

* **service:** keep an acknowledged retirement valid after its admission expires ([#939](https://github.com/oisin-ee/dogsled/issues/939)) ([48f1b04](https://github.com/oisin-ee/dogsled/commit/48f1b04be215db2d625ac89644e7cffda8ce286c))

## [0.57.22](https://github.com/oisin-ee/dogsled/compare/v0.57.21...v0.57.22) (2026-12-25)


### Bug Fixes

* **shell:** count sleep in command deadlines ([#937](https://github.com/oisin-ee/dogsled/issues/937)) ([8a3c0a9](https://github.com/oisin-ee/dogsled/commit/8a3c0a9454db1ae2d3cdbf75cf2649e090cb2b43))

## [0.57.21](https://github.com/oisin-ee/dogsled/compare/v0.57.20...v0.57.21) (2026-12-25)


### Bug Fixes

* **service:** spread the hourly branch re-check over passes ([#935](https://github.com/oisin-ee/dogsled/issues/935)) ([2030118](https://github.com/oisin-ee/dogsled/commit/2030118015a53f948518157343577dd5559fd5d1))
* **web:** name the agent in the ask header as its lead page does, without an autonomy sentence ([#934](https://github.com/oisin-ee/dogsled/issues/934)) ([fddec0d](https://github.com/oisin-ee/dogsled/commit/fddec0d02d683870023ae791859e18f72da97848))

## [0.57.20](https://github.com/oisin-ee/dogsled/compare/v0.57.19...v0.57.20) (2026-12-25)


### Bug Fixes

* **work:** settle a cancelled job for an unknown host at the origin ([#932](https://github.com/oisin-ee/dogsled/issues/932)) ([afa054c](https://github.com/oisin-ee/dogsled/commit/afa054c38af42cc37a18cfc4e27c8681e68fb8ab))

## [0.57.19](https://github.com/oisin-ee/dogsled/compare/v0.57.18...v0.57.19) (2026-12-25)


### Bug Fixes

* **ask:** show a plan's title once ([#928](https://github.com/oisin-ee/dogsled/issues/928)) ([01f5311](https://github.com/oisin-ee/dogsled/commit/01f5311670cc9d9f3d810256f0a9da077bc95ff2)), closes [#927](https://github.com/oisin-ee/dogsled/issues/927)
* **observation:** send each peer export after the first as a patch ([#930](https://github.com/oisin-ee/dogsled/issues/930)) ([aa6a281](https://github.com/oisin-ee/dogsled/commit/aa6a2813d8c33042a0a5c587f4d08d2730d56781)), closes [#926](https://github.com/oisin-ee/dogsled/issues/926)
* **service:** restart serve when another installer replaces its binary ([#931](https://github.com/oisin-ee/dogsled/issues/931)) ([b5019c3](https://github.com/oisin-ee/dogsled/commit/b5019c3336fa998a024f647e258968caa9157876))

## [0.57.18](https://github.com/oisin-ee/dogsled/compare/v0.57.17...v0.57.18) (2026-12-23)


### Bug Fixes

* **hosts:** compress peer SSH connections ([#923](https://github.com/oisin-ee/dogsled/issues/923)) ([ce00877](https://github.com/oisin-ee/dogsled/commit/ce008770657eef8826df6bbe054f53f192bae923))
* **observation:** give peer replies a turn between exports ([#925](https://github.com/oisin-ee/dogsled/issues/925)) ([9d4b310](https://github.com/oisin-ee/dogsled/commit/9d4b310868b7e2a49b91d66679ee5e44e7f6ebd2))

## [0.57.17](https://github.com/oisin-ee/dogsled/compare/v0.57.16...v0.57.17) (2026-12-22)


### Bug Fixes

* **ask:** show questions and plan screenshots inline ([#920](https://github.com/oisin-ee/dogsled/issues/920)) ([cdc93fd](https://github.com/oisin-ee/dogsled/commit/cdc93fdcb036ffa41c28f31aea317018255fb249))
* **observation:** keep a peer whose export is still arriving ([#921](https://github.com/oisin-ee/dogsled/issues/921)) ([ffe7239](https://github.com/oisin-ee/dogsled/commit/ffe723902163c73d7d6e6e0954f0a5baa761528f))

## [0.57.16](https://github.com/oisin-ee/dogsled/compare/v0.57.15...v0.57.16) (2026-12-22)


### Bug Fixes

* **web:** keep the location-row comment out of the Tailwind class scan ([#917](https://github.com/oisin-ee/dogsled/issues/917)) ([866ae76](https://github.com/oisin-ee/dogsled/commit/866ae76323d8905fdc2f6048f01e9304a80efac5))
* **web:** open New lead pickers as dropdowns and match model search by terms ([#914](https://github.com/oisin-ee/dogsled/issues/914)) ([4f0e303](https://github.com/oisin-ee/dogsled/commit/4f0e3039e0e54a3de375922d5446b4b1791cd003))
* **web:** stop the New lead Location select crashing on a host choice ([#916](https://github.com/oisin-ee/dogsled/issues/916)) ([8a20276](https://github.com/oisin-ee/dogsled/commit/8a20276374e6a41072b17b84f1dec592ebc6a5c7))

## [0.57.15](https://github.com/oisin-ee/dogsled/compare/v0.57.14...v0.57.15) (2026-12-16)


### Bug Fixes

* **done:** settle handoff marks that another close finished ([#912](https://github.com/oisin-ee/dogsled/issues/912)) ([dd515b3](https://github.com/oisin-ee/dogsled/commit/dd515b3be19a4712bc8f39d2836994c3403a4e1c))

## [0.57.14](https://github.com/oisin-ee/dogsled/compare/v0.57.13...v0.57.14) (2026-12-16)


### Bug Fixes

* **drop:** run a retained branch's drop on its owner's host without a host name ([#909](https://github.com/oisin-ee/dogsled/issues/909)) ([093ed84](https://github.com/oisin-ee/dogsled/commit/093ed8471bdb01e20598f7953b4ddacad29000e1))

## [0.57.13](https://github.com/oisin-ee/dogsled/compare/v0.57.12...v0.57.13) (2026-12-16)


### Bug Fixes

* **holds:** read reservations and preparations before their owners ([d7f7d8e](https://github.com/oisin-ee/dogsled/commit/d7f7d8e6300f09d73a3bf73f2152ffb79c6e0849))
* **observation:** drop a closed pane's filters instead of failing the Herdr subscription ([#908](https://github.com/oisin-ee/dogsled/issues/908)) ([a7e9e29](https://github.com/oisin-ee/dogsled/commit/a7e9e2961239f4427fef34e52c4fd91248249a9c))
* **update:** retry the Pi plugin step until npm serves the binary's version ([c66b094](https://github.com/oisin-ee/dogsled/commit/c66b094d89017c27a588577ad1da11f405972caa))

## [0.57.12](https://github.com/oisin-ee/dogsled/compare/v0.57.11...v0.57.12) (2026-12-16)


### Bug Fixes

* **holds:** stop reading a notification failure's id as a request's completion evidence ([#905](https://github.com/oisin-ee/dogsled/issues/905)) ([a3d8bac](https://github.com/oisin-ee/dogsled/commit/a3d8bacb66c3a30a0a6943649d71e0b018ba42ec))
* **settle:** fence the validity of an intake that saved no ticket or admission ([514f885](https://github.com/oisin-ee/dogsled/commit/514f8852ba745c786cfdbde994d99c48a654d840))
* **settle:** release a peer's validity for a request cancelled before it started ([7e9e200](https://github.com/oisin-ee/dogsled/commit/7e9e200f97720101805c8b996ae7d001ebe8cadb))
* **units:** settle a closed owner's task whose child another session claimed ([#902](https://github.com/oisin-ee/dogsled/issues/902)) ([a4c0967](https://github.com/oisin-ee/dogsled/commit/a4c0967f388c3f202c85cfb334c6236794855735))
* **units:** settle a host's validity for a unit release it accepted with its unstarted fence ([49ea647](https://github.com/oisin-ee/dogsled/commit/49ea647f133b0c71e09008a0a3b38d93fb807148))

## [0.57.11](https://github.com/oisin-ee/dogsled/compare/v0.57.10...v0.57.11) (2026-12-16)


### Bug Fixes

* **close:** let the owner close a lead whose pane ID another terminal reuses ([#901](https://github.com/oisin-ee/dogsled/issues/901)) ([5677fa8](https://github.com/oisin-ee/dogsled/commit/5677fa88d8606061dd959dfe79be7c7b0fb9bdd8))
* **launch:** release a closed child's references once its branch is gone ([#898](https://github.com/oisin-ee/dogsled/issues/898)) ([1cc7a9a](https://github.com/oisin-ee/dogsled/commit/1cc7a9a1d0b19706387aa1b62c920b37c11c0170))
* **prune:** settle a closed owner's task whose resource alone was closed ([#900](https://github.com/oisin-ee/dogsled/issues/900)) ([06ee05a](https://github.com/oisin-ee/dogsled/commit/06ee05a14feba1edf6a5e5072ce9f99756c0a4dd))
* **prune:** settle the tasks that a finished prune left ([#899](https://github.com/oisin-ee/dogsled/issues/899)) ([8052333](https://github.com/oisin-ee/dogsled/commit/80523333e79a1e9f3722e094e66ce6c06784ebe7))
* **retire:** send an adopted retirement's release to the host that holds it ([#893](https://github.com/oisin-ee/dogsled/issues/893)) ([204526f](https://github.com/oisin-ee/dogsled/commit/204526f434ef6dbc72194a3e1bf84bc4f51d00f4))
* **settle:** release the validity a host holds for a request that ran elsewhere ([#896](https://github.com/oisin-ee/dogsled/issues/896)) ([535898c](https://github.com/oisin-ee/dogsled/commit/535898ca683964af388302f49071c8ba4442c0d6))
* **settle:** settle a failed dispatch that never launched once its retirement is acknowledged ([#897](https://github.com/oisin-ee/dogsled/issues/897)) ([2cc577b](https://github.com/oisin-ee/dogsled/commit/2cc577b3e30e900fe307c65d96639b6dd711d491))
* **settle:** settle a placement grant whose origin proved its completion ([#895](https://github.com/oisin-ee/dogsled/issues/895)) ([68bda9c](https://github.com/oisin-ee/dogsled/commit/68bda9c68a9ffc9f93a61230b69c696f13240a8d))

## [0.57.10](https://github.com/oisin-ee/dogsled/compare/v0.57.9...v0.57.10) (2026-12-16)


### Bug Fixes

* **close:** settle each task that a closed owner's prune releases ([#892](https://github.com/oisin-ee/dogsled/issues/892)) ([bd3ac5e](https://github.com/oisin-ee/dogsled/commit/bd3ac5ecb224b0fdd1b1b9b7a6296fb4151d2f7c))
* **leads:** settle a routed lead's origin validity from its host's answer ([#890](https://github.com/oisin-ee/dogsled/issues/890)) ([ad3d71c](https://github.com/oisin-ee/dogsled/commit/ad3d71c58667663b2d59583171cfec3740e79b35))

## [0.57.9](https://github.com/oisin-ee/dogsled/compare/v0.57.8...v0.57.9) (2026-12-16)


### Bug Fixes

* **close:** release the tasks of a vanished owner pane on the owner's close ([#889](https://github.com/oisin-ee/dogsled/issues/889)) ([4b0aa30](https://github.com/oisin-ee/dogsled/commit/4b0aa30b44c77ec78cebc8f4e8406e5921a1e462))
* **done:** retire signal and unsealed done marks that their pane outlived ([#884](https://github.com/oisin-ee/dogsled/issues/884)) ([ed19cad](https://github.com/oisin-ee/dogsled/commit/ed19cad46ca835be807b72fc86461f65a353ab84))
* **holds:** stop holding the validity of a lead its owner closed ([#881](https://github.com/oisin-ee/dogsled/issues/881)) ([e90df8d](https://github.com/oisin-ee/dogsled/commit/e90df8d41ffa291fdab8250fc16727a994b98e33))
* **launch:** leave a launch alone while its dispatch holds the admission ([#888](https://github.com/oisin-ee/dogsled/issues/888)) ([b45f43f](https://github.com/oisin-ee/dogsled/commit/b45f43f5ac19b08dff0bbe20f0faf289ffffbc1c))
* **launch:** release a closed agent's references from its host's terminal record ([#878](https://github.com/oisin-ee/dogsled/issues/878)) ([b7d81b9](https://github.com/oisin-ee/dogsled/commit/b7d81b9e63b1d3deca503cb390e9cb8cb7374390))
* **placement:** complete the grant of a preparation that failed before its claim ([#886](https://github.com/oisin-ee/dogsled/issues/886)) ([5436c1a](https://github.com/oisin-ee/dogsled/commit/5436c1a6bec37ca432b9b6d9f915a168db0e768a))
* **placement:** settle a retired placement that saved its result ([#882](https://github.com/oisin-ee/dogsled/issues/882)) ([78d051c](https://github.com/oisin-ee/dogsled/commit/78d051c20b6dab4ae41487a81bc8dfbbeb066e9b))
* **work:** cancel a failed agent ticket that never started ([#883](https://github.com/oisin-ee/dogsled/issues/883)) ([3908325](https://github.com/oisin-ee/dogsled/commit/39083259b3ceabb2ed14526d65300d82dd2affa0))
* **work:** cancel and settle placements that stopped before their grant ([#885](https://github.com/oisin-ee/dogsled/issues/885)) ([fbfe9ef](https://github.com/oisin-ee/dogsled/commit/fbfe9efb567755a76d30671175a9b0db1eb44e70))
* **work:** save not_started for a ticket cancelled before its admission ([#880](https://github.com/oisin-ee/dogsled/issues/880)) ([900057a](https://github.com/oisin-ee/dogsled/commit/900057a27c09330424b3cac74aa79cc6b9a81b93))
* **work:** settle failed and abandoned dispatches that saved no admission or ticket ([#887](https://github.com/oisin-ee/dogsled/issues/887)) ([22b96c8](https://github.com/oisin-ee/dogsled/commit/22b96c8ad2e8e62844e6024bb2fc919d5d4a38ea))

## [0.57.8](https://github.com/oisin-ee/dogsled/compare/v0.57.7...v0.57.8) (2026-12-15)


### Bug Fixes

* **launch:** settle a lost agent launch from its host's terminal record ([#875](https://github.com/oisin-ee/dogsled/issues/875)) ([f43b5c1](https://github.com/oisin-ee/dogsled/commit/f43b5c14c2b7660615d624cebd2d8d24065a5887))
* **lead-prune:** release a closed lead's ended units as their provider ([#877](https://github.com/oisin-ee/dogsled/issues/877)) ([0c87120](https://github.com/oisin-ee/dogsled/commit/0c87120b0c3c2c6b2e1f011ccedc216bf21b6540))

## [0.57.7](https://github.com/oisin-ee/dogsled/compare/v0.57.6...v0.57.7) (2026-12-15)


### Bug Fixes

* **inbox:** let a notification failure age out like a failed inbox record ([#871](https://github.com/oisin-ee/dogsled/issues/871)) ([5e0443d](https://github.com/oisin-ee/dogsled/commit/5e0443d0c9b9a4aa952e234a4dfd46cadcc1fe7f))
* **jobs:** acknowledge an origin's unstarted release of a retired ownerless validity ([#873](https://github.com/oisin-ee/dogsled/issues/873)) ([44a8db5](https://github.com/oisin-ee/dogsled/commit/44a8db59a9e71c3b443d570949cc34c3c719143f))
* **launch:** settle a job whose dispatch lost its result after the host ran it ([#869](https://github.com/oisin-ee/dogsled/issues/869)) ([710b37c](https://github.com/oisin-ee/dogsled/commit/710b37c2d6c8d1c1be5d82523373569a0ae99e55))
* **sidebar:** run each build in its own Herdr installation's directory ([#872](https://github.com/oisin-ee/dogsled/issues/872)) ([0d07335](https://github.com/oisin-ee/dogsled/commit/0d07335940b892c0565e2f37e8e116e701341b47))

## [0.57.6](https://github.com/oisin-ee/dogsled/compare/v0.57.5...v0.57.6) (2026-12-15)


### Bug Fixes

* **cleanup:** wait for a running teardown before a prune reads its checkout ([#866](https://github.com/oisin-ee/dogsled/issues/866)) ([7f36ad6](https://github.com/oisin-ee/dogsled/commit/7f36ad61efdd6038f50a0474b617c0b2facdee84))
* **close:** let a custodian close the child it claimed ([#865](https://github.com/oisin-ee/dogsled/issues/865)) ([50fe212](https://github.com/oisin-ee/dogsled/commit/50fe2129deccc251179e23cdaff968f0118b3cfe))
* **jobs:** type only the wrapper into a job's pane ([#864](https://github.com/oisin-ee/dogsled/issues/864)) ([2974d6e](https://github.com/oisin-ee/dogsled/commit/2974d6ebf4b2644e222ca02206912bc0ea2a89d6))
* **launch:** settle a lost dispatch on its host's no-start proof ([#862](https://github.com/oisin-ee/dogsled/issues/862)) ([3f9791e](https://github.com/oisin-ee/dogsled/commit/3f9791ec87973d2808f8bac77164be4f6a59131f))
* **preparation:** settle ownerless validity from a released retirement receipt ([#868](https://github.com/oisin-ee/dogsled/issues/868)) ([b7301dd](https://github.com/oisin-ee/dogsled/commit/b7301ddbe77350c3dfe0406d8a25cf3c920536a4))
* **sweep:** withdraw an unfinished close whose pane is gone ([#867](https://github.com/oisin-ee/dogsled/issues/867)) ([6a2693a](https://github.com/oisin-ee/dogsled/commit/6a2693a09cd986deac9366d961c98878f021f277))

## [0.57.5](https://github.com/oisin-ee/dogsled/compare/v0.57.4...v0.57.5) (2026-12-15)


### Bug Fixes

* **close:** act on the requested launch's own checkout in a reused pane ([#856](https://github.com/oisin-ee/dogsled/issues/856)) ([8709ac5](https://github.com/oisin-ee/dogsled/commit/8709ac55c478e16826d55585972d8d73c680a935))
* **close:** let a lead close a child that Herdr restored in a new terminal ([#842](https://github.com/oisin-ee/dogsled/issues/842)) ([dbda393](https://github.com/oisin-ee/dogsled/commit/dbda393738918f370ff60402d20e1f5542b32e71))
* **close:** name the host's own item when a peer closes by pane ([#849](https://github.com/oisin-ee/dogsled/issues/849)) ([40f0309](https://github.com/oisin-ee/dogsled/commit/40f030919a3ad9d2f24638edcd962f54441b1553))
* **close:** name the last failure of an unfinished close ([#851](https://github.com/oisin-ee/dogsled/issues/851)) ([262c0d1](https://github.com/oisin-ee/dogsled/commit/262c0d112c1aa89368ed5b9d7e9a4b27cef0e291))
* **close:** wait for a running teardown instead of calling its outcome unknown ([#847](https://github.com/oisin-ee/dogsled/issues/847)) ([c3baf04](https://github.com/oisin-ee/dogsled/commit/c3baf045c65aa85e637441a88d4947ccd315e98d))
* **close:** wait for any running teardown of the checkout before reading it ([#850](https://github.com/oisin-ee/dogsled/issues/850)) ([d1b0d03](https://github.com/oisin-ee/dogsled/commit/d1b0d03142e8f6cb0b2d3d86528f592b37eab3c4))
* **close:** withdraw any unfinished close whose pane is gone ([#848](https://github.com/oisin-ee/dogsled/issues/848)) ([5cf2f20](https://github.com/oisin-ee/dogsled/commit/5cf2f206535c4188e095ca5bbe43b94ece502c26))
* **holds:** name a prune for a checkout whose launch lost its pane ([#853](https://github.com/oisin-ee/dogsled/issues/853)) ([857d946](https://github.com/oisin-ee/dogsled/commit/857d946053c1a9a7ec0160602a09b44257275b8c))
* **holds:** name cleanup authority for a claim without owner provenance ([#845](https://github.com/oisin-ee/dogsled/issues/845)) ([110c6ed](https://github.com/oisin-ee/dogsled/commit/110c6ed785916d918094338c0c62417ced6ab18b))
* **holds:** settle historical ownerless validity once a retirement releases it ([#861](https://github.com/oisin-ee/dogsled/issues/861)) ([710dd23](https://github.com/oisin-ee/dogsled/commit/710dd236b5b9cb95cefe380e989566bd29feaf19))
* **hosts:** resolve a published peer before this machine's hostname ([#843](https://github.com/oisin-ee/dogsled/issues/843)) ([eb689fb](https://github.com/oisin-ee/dogsled/commit/eb689fbe21e32cbef85d43809c7e318d04ea14da))
* **integration:** keep a proved merged pull request head as a landing ref ([#844](https://github.com/oisin-ee/dogsled/issues/844)) ([56e37a5](https://github.com/oisin-ee/dogsled/commit/56e37a5d1372937c935a88c869eb1ae9eda56b01))
* **jobs:** let an unstarted release settle validity saved without its owner ([#858](https://github.com/oisin-ee/dogsled/issues/858)) ([63693c4](https://github.com/oisin-ee/dogsled/commit/63693c409507aee1c0fdf5cd16b25f051e809649))
* **jobs:** let stop end a claiming intent whose launch stopped ([#860](https://github.com/oisin-ee/dogsled/issues/860)) ([ae9e87e](https://github.com/oisin-ee/dogsled/commit/ae9e87e76a2b80c3f29558894e30c6a9e6cbbc28))
* **work:** release an unstarted request on the host it named ([#857](https://github.com/oisin-ee/dogsled/issues/857)) ([9d3649a](https://github.com/oisin-ee/dogsled/commit/9d3649a4f665d0d5b62fe8ff1e7ce882edc37450))
* **work:** release every cancelled request that never started ([#852](https://github.com/oisin-ee/dogsled/issues/852)) ([6c1caf8](https://github.com/oisin-ee/dogsled/commit/6c1caf8487c7189a76f1d74785b6a89854257f4c))


### Performance Improvements

* **items:** read only the items a caller needs ([#855](https://github.com/oisin-ee/dogsled/issues/855)) ([d90bdd4](https://github.com/oisin-ee/dogsled/commit/d90bdd40c0d9131275e53ba4aa151c5c13f98ff2))
* **store:** check a cached connection's schema version inside its transaction ([#841](https://github.com/oisin-ee/dogsled/issues/841)) ([8af0c6e](https://github.com/oisin-ee/dogsled/commit/8af0c6e4385c28718f25020f1744dd9adac926d4))
* **work:** expire request tickets and sidecars only once they can be due ([#839](https://github.com/oisin-ee/dogsled/issues/839)) ([c924aa2](https://github.com/oisin-ee/dogsled/commit/c924aa208633c6dc4b4142c5799f0866b592082c))


### Reverts

* **jobs:** keep ownerless validity out of unstarted release proof ([#859](https://github.com/oisin-ee/dogsled/issues/859)) ([62b5549](https://github.com/oisin-ee/dogsled/commit/62b554910ba74e19f0483e75fab54d47835dacc9))

## [0.57.4](https://github.com/oisin-ee/dogsled/compare/v0.57.3...v0.57.4) (2026-12-14)


### Bug Fixes

* **units:** acknowledge the reference release of a launch the host confirmed never started ([#835](https://github.com/oisin-ee/dogsled/issues/835)) ([af75d93](https://github.com/oisin-ee/dogsled/commit/af75d93accb1d0623b29ea8012ba22f0c7c5ff8f))


### Performance Improvements

* **store:** upgrade rusqlite to 0.44 so cached statements are not compiled again ([#838](https://github.com/oisin-ee/dogsled/issues/838)) ([a18ae3b](https://github.com/oisin-ee/dogsled/commit/a18ae3bfabbfe5d29f5d15d17d837d3a106d56a5))
* **units:** commit a reference release retry only when it changed ([#837](https://github.com/oisin-ee/dogsled/issues/837)) ([c58dc1f](https://github.com/oisin-ee/dogsled/commit/c58dc1f7e98e66cb346262243ffcd36568e0014a))

## [0.57.3](https://github.com/oisin-ee/dogsled/compare/v0.57.2...v0.57.3) (2026-12-14)


### Bug Fixes

* **observation:** say why a peer source is not available, on the reader's clock ([#834](https://github.com/oisin-ee/dogsled/issues/834)) ([993ee8e](https://github.com/oisin-ee/dogsled/commit/993ee8ef93cef3a3173378d03dd4ae2b6c2b4731))


### Performance Improvements

* **launch:** skip custody release checks for launches without a custody ([#833](https://github.com/oisin-ee/dogsled/issues/833)) ([9d8dc10](https://github.com/oisin-ee/dogsled/commit/9d8dc1010ad8ab7ce79b487a082f8744489571ce))
* **work:** read only admissions old enough to expire ([#831](https://github.com/oisin-ee/dogsled/issues/831)) ([a6d0487](https://github.com/oisin-ee/dogsled/commit/a6d04874c41b908300c2d5c9a96022f75d93d699))

## [0.57.2](https://github.com/oisin-ee/dogsled/compare/v0.57.1...v0.57.2) (2026-12-14)


### Bug Fixes

* **peer:** give the channel child pipes, not sockets, for its stdio ([#830](https://github.com/oisin-ee/dogsled/issues/830)) ([5132a91](https://github.com/oisin-ee/dogsled/commit/5132a9132bdc839226b92fc8dcb4697724e7a01d))
* **peer:** say why a stale peer's facts are not current instead of 'service: up' ([#829](https://github.com/oisin-ee/dogsled/issues/829)) ([6785478](https://github.com/oisin-ee/dogsled/commit/67854784e69272610d519e355d5e17810c5ad0f3))
* **peer:** stop a channel's stdio waits when its process stops ([#827](https://github.com/oisin-ee/dogsled/issues/827)) ([7c28e6c](https://github.com/oisin-ee/dogsled/commit/7c28e6c8e11b6b4a7e817f33c2ee82b17758b0c7))


### Performance Improvements

* **done:** save a handoff mark only when its branch changed ([#828](https://github.com/oisin-ee/dogsled/issues/828)) ([797937a](https://github.com/oisin-ee/dogsled/commit/797937ac96c90dc5224699fd10934e3bf3af6d4a))
* **store:** find a query's columns once instead of scanning names per field ([#825](https://github.com/oisin-ee/dogsled/issues/825)) ([8f67ad6](https://github.com/oisin-ee/dogsled/commit/8f67ad66b7de43034621af779baef080b80f0d16))

## [0.57.1](https://github.com/oisin-ee/dogsled/compare/v0.57.0...v0.57.1) (2026-12-13)


### Bug Fixes

* **peers:** keep the real cause when a peer channel fails ([#819](https://github.com/oisin-ee/dogsled/issues/819)) ([3c4a4ca](https://github.com/oisin-ee/dogsled/commit/3c4a4cae5cd4e6e71ddcbc47190cc87074dfb1f8))


### Performance Improvements

* **admissions:** read only the admissions a unit or release pass acts on ([#822](https://github.com/oisin-ee/dogsled/issues/822)) ([84974ca](https://github.com/oisin-ee/dogsled/commit/84974ca3f8636de1394827f417ff131af7c5054e))
* **holds:** decode each settlement record once per holds pass ([#824](https://github.com/oisin-ee/dogsled/issues/824)) ([da06e7f](https://github.com/oisin-ee/dogsled/commit/da06e7f45d48ec3a89432e562e4a076623eda04f))
* **observation:** hold one serialized copy of each published member ([#821](https://github.com/oisin-ee/dogsled/issues/821)) ([51b6562](https://github.com/oisin-ee/dogsled/commit/51b6562172641fb8a2f4b995e2fc72066176f3fd))

## [0.57.0](https://github.com/oisin-ee/dogsled/compare/v0.56.1...v0.57.0) (2026-12-12)


### Features

* **portal:** restart a Pi session from its header ([#812](https://github.com/oisin-ee/dogsled/issues/812)) ([7598f4d](https://github.com/oisin-ee/dogsled/commit/7598f4d46f6672b02f028b131d909bcec55e524f))
* **restart:** restart a Pi session in its own pane ([#811](https://github.com/oisin-ee/dogsled/issues/811)) ([e7e7feb](https://github.com/oisin-ee/dogsled/commit/e7e7feb7fb48d6432cf293c7948ced255781b48c))


### Bug Fixes

* **ios:** keep the lead chat on screen when the keyboard opens ([#810](https://github.com/oisin-ee/dogsled/issues/810)) ([0bb17ee](https://github.com/oisin-ee/dogsled/commit/0bb17ee8864e0a2742c7615d6e6667a54e5befee))
* **ios:** match the approved answer page and composer ([#808](https://github.com/oisin-ee/dogsled/issues/808)) ([6f5757c](https://github.com/oisin-ee/dogsled/commit/6f5757cfd4de3c390a8e2863c33cf4b0cb931883))
* **ipc:** keep a reply that arrives before a socket option on macOS ([#815](https://github.com/oisin-ee/dogsled/issues/815)) ([db4acc2](https://github.com/oisin-ee/dogsled/commit/db4acc293eaad55f005e8618bf6405b250dec6ec))
* **native:** render Markdown in the iOS and Android apps ([#809](https://github.com/oisin-ee/dogsled/issues/809)) ([eb4d440](https://github.com/oisin-ee/dogsled/commit/eb4d44076c8536279783fb664edb6f12007b5f88))
* **web:** show every lead action in the desktop header ([#806](https://github.com/oisin-ee/dogsled/issues/806)) ([9e668f5](https://github.com/oisin-ee/dogsled/commit/9e668f593be9f9617143928c30d563105ae7518c))


### Performance Improvements

* **serve:** allocate with jemalloc and log its heap each minute ([#813](https://github.com/oisin-ee/dogsled/issues/813)) ([79ecd39](https://github.com/oisin-ee/dogsled/commit/79ecd39ea969cac7cc286611d3667703a8d75df7))

## [0.56.1](https://github.com/oisin-ee/dogsled/compare/v0.56.0...v0.56.1) (2026-12-11)


### Performance Improvements

* **admission:** project a cancellation onto its own ticket only ([#805](https://github.com/oisin-ee/dogsled/issues/805)) ([fe9d522](https://github.com/oisin-ee/dogsled/commit/fe9d5221b6fbbeb9a142a92eaff3ce73a605512c))
* **holds:** decode the admissions once per holds pass ([#802](https://github.com/oisin-ee/dogsled/issues/802)) ([888cbd0](https://github.com/oisin-ee/dogsled/commit/888cbd04a6e85e99549b6f383b5e6f59ee77fc8f))
* **retention:** read one launch's item, mark and custody by key ([#804](https://github.com/oisin-ee/dogsled/issues/804)) ([58b78dd](https://github.com/oisin-ee/dogsled/commit/58b78dd31a552128da24b75798d051c6b8d81f56))

## [0.56.0](https://github.com/oisin-ee/dogsled/compare/v0.55.1...v0.56.0) (2026-12-11)


### Features

* **android:** distribute signed release APKs through Firebase App Distribution ([#798](https://github.com/oisin-ee/dogsled/issues/798)) ([a507427](https://github.com/oisin-ee/dogsled/commit/a50742795ce82df0c513537e6e6a7acd059d18dc))
* **serve:** log per-lane and process CPU time in the timing line ([#794](https://github.com/oisin-ee/dogsled/issues/794)) ([2edd094](https://github.com/oisin-ee/dogsled/commit/2edd09446b03e296bfe521ce0c0bca854c65ecb8))


### Bug Fixes

* **dev:** serve the apps' entrance on loopback in the development stack ([#797](https://github.com/oisin-ee/dogsled/issues/797)) ([76d9a9e](https://github.com/oisin-ee/dogsled/commit/76d9a9ee3ffcfc01eccfc52c5948d622df35bb79))
* **jobs:** let the operator end a started job that has no process record ([#800](https://github.com/oisin-ee/dogsled/issues/800)) ([5374194](https://github.com/oisin-ee/dogsled/commit/5374194af11ac6ef7d80f3626ddb88afb42f7f8c))
* **probe:** count reclaimable cgroup memory toward admission ([#796](https://github.com/oisin-ee/dogsled/issues/796)) ([d20f275](https://github.com/oisin-ee/dogsled/commit/d20f27518fbe3486abc1c909c0a1f38b23672acc))
* **units:** settle a possibly launched unit on its host's no-start proof ([#801](https://github.com/oisin-ee/dogsled/issues/801)) ([660c90d](https://github.com/oisin-ee/dogsled/commit/660c90db91b18cf0256302ade54e80b245d9cee8))

## [0.55.1](https://github.com/oisin-ee/dogsled/compare/v0.55.0...v0.55.1) (2026-12-11)


### Bug Fixes

* **cancel:** release a retired never-started job on its execution host ([#792](https://github.com/oisin-ee/dogsled/issues/792)) ([a804f6f](https://github.com/oisin-ee/dogsled/commit/a804f6ff778f70affe31ccd5cae280b1c7f9918e))
* **placement:** settle a placement cancelled before any host was asked ([#790](https://github.com/oisin-ee/dogsled/issues/790)) ([91e0394](https://github.com/oisin-ee/dogsled/commit/91e0394c9dc7213f6a917ffbfed2b2b242f6f74f))
* **validity:** bind request authority only when a host grants capacity ([#793](https://github.com/oisin-ee/dogsled/issues/793)) ([6de01d2](https://github.com/oisin-ee/dogsled/commit/6de01d2853e0367c3d130f74baca85ed13d5af90))

## [0.55.0](https://github.com/oisin-ee/dogsled/compare/v0.54.0...v0.55.0) (2026-12-11)


### Features

* **android:** wire Trailhead slots to core projections ([#766](https://github.com/oisin-ee/dogsled/issues/766)) ([59e72ce](https://github.com/oisin-ee/dogsled/commit/59e72ce3e3d6f76cd0a1d1c56a21205438f31920))
* **core:** supply Trailhead data and intents across the portal ([#760](https://github.com/oisin-ee/dogsled/issues/760)) ([49a4ede](https://github.com/oisin-ee/dogsled/commit/49a4edebf65d6af743d29f813cba3a55c9eeeb83))
* **ios:** wire Trailhead controls to C2 projections ([#764](https://github.com/oisin-ee/dogsled/issues/764)) ([372e1a5](https://github.com/oisin-ee/dogsled/commit/372e1a59c0ae7be5c315c8e7d3b9befa97ce8124))
* **land:** check the proposed PR merge in a machine-host job ([#769](https://github.com/oisin-ee/dogsled/issues/769)) ([608b757](https://github.com/oisin-ee/dogsled/commit/608b757638f9a56051e856eddef2bbacfefc9e80))
* **todo:** start local work without a dispatch contract and guard waits ([#749](https://github.com/oisin-ee/dogsled/issues/749)) ([6c996f9](https://github.com/oisin-ee/dogsled/commit/6c996f98b817cdfb36b2621a50c143d5ffae14ea))
* **web:** bind Trailhead slots to core projections ([#765](https://github.com/oisin-ee/dogsled/issues/765)) ([50846e6](https://github.com/oisin-ee/dogsled/commit/50846e6d2527b18039c286fbc22db4c4179e5bc5))


### Bug Fixes

* **done:** check a worktree that a removal marked as an agent worktree ([#780](https://github.com/oisin-ee/dogsled/issues/780)) ([29b2de6](https://github.com/oisin-ee/dogsled/commit/29b2de6546329896e735c8adbfd6824f35b32a6b))
* **holds:** name the owner's host for a retained branch's drop ([#770](https://github.com/oisin-ee/dogsled/issues/770)) ([2e2c851](https://github.com/oisin-ee/dogsled/commit/2e2c85198153a4b31e1a3f785d15505c057b0ae3))
* **jobs:** end a started job whose processes are gone ([#777](https://github.com/oisin-ee/dogsled/issues/777)) ([422c493](https://github.com/oisin-ee/dogsled/commit/422c49377b7936ac3fee0afa526e8741364027ab))
* **mcp:** give place and run the setup budget for worktree preparation ([#782](https://github.com/oisin-ee/dogsled/issues/782)) ([b49b637](https://github.com/oisin-ee/dogsled/commit/b49b637536a05c458028dbf3586f911c875ef60f))
* **native:** clear the release-candidate warnings of the Trailhead shells ([#774](https://github.com/oisin-ee/dogsled/issues/774)) ([d370b63](https://github.com/oisin-ee/dogsled/commit/d370b6325643bac23937e35bb114b47202885f28))
* **observation:** recover peers after shared SSH sessions stop making progress ([#785](https://github.com/oisin-ee/dogsled/issues/785)) ([ba91a5c](https://github.com/oisin-ee/dogsled/commit/ba91a5cd3db5cdce463e2fc473714d7db44594b3))
* **placement:** settle a placement whose preparation was retired ([#783](https://github.com/oisin-ee/dogsled/issues/783)) ([c99daef](https://github.com/oisin-ee/dogsled/commit/c99daefe132b22c2ad21fab9a769b0c5aa5c2133))
* **prepare:** run repository setup outside the lifecycle lock ([#771](https://github.com/oisin-ee/dogsled/issues/771)) ([d68753b](https://github.com/oisin-ee/dogsled/commit/d68753bd1f487a9e558df9e17d05a7cfca009ad0))
* **prepare:** settle a preparation whose deadline passed during setup ([#781](https://github.com/oisin-ee/dogsled/issues/781)) ([85ff070](https://github.com/oisin-ee/dogsled/commit/85ff0707533ac8dc274fbded27ce30543829d33d))
* **prune:** name the skipped repository when a checkout has no candidate ([#581](https://github.com/oisin-ee/dogsled/issues/581)) ([ca41d44](https://github.com/oisin-ee/dogsled/commit/ca41d4431575e2ad70a164d82a7b299cfd91f4ce))
* **retirement:** retire a request on a host that never prepared it ([#775](https://github.com/oisin-ee/dogsled/issues/775)) ([46ba442](https://github.com/oisin-ee/dogsled/commit/46ba4422cade41b4ff5ddde08cf5c1552972df40))
* **trailhead:** match the approved mocks on web, iOS and Android ([#784](https://github.com/oisin-ee/dogsled/issues/784)) ([e63a3c5](https://github.com/oisin-ee/dogsled/commit/e63a3c5fe291fcc19d2ac6b070fa94477fb8051f))
* **worktree:** delete removed checkout files outside the lifecycle lock ([#773](https://github.com/oisin-ee/dogsled/issues/773)) ([a886698](https://github.com/oisin-ee/dogsled/commit/a886698ab37522fc81535bad20882159fedd7062))
* **worktree:** run teardown outside the lifecycle lock ([#776](https://github.com/oisin-ee/dogsled/issues/776)) ([7ad45b0](https://github.com/oisin-ee/dogsled/commit/7ad45b0ad37f210136457866aa4af4f2e813ff23))

## [0.54.0](https://github.com/oisin-ee/dogsled/compare/v0.53.0...v0.54.0) (2026-12-10)


### Features

* **android:** add Trailhead destinations and restyle Inbox and Ask ([#737](https://github.com/oisin-ee/dogsled/issues/737)) ([9d3506e](https://github.com/oisin-ee/dogsled/commit/9d3506ebebbaf5ed26241ba4e3d36ab77846298d))
* **android:** add Trailhead leads, thread tabs, and fleet controls ([#740](https://github.com/oisin-ee/dogsled/issues/740)) ([ed7c92a](https://github.com/oisin-ee/dogsled/commit/ed7c92a27ddd4ecb3bfaa2830a588af8085f4c68))
* **android:** align Trailhead phone screens with approved mocks ([#758](https://github.com/oisin-ee/dogsled/issues/758)) ([b0f9cfd](https://github.com/oisin-ee/dogsled/commit/b0f9cfdde7c2d718abeae9ccb3ba939f58204840))
* **android:** show the lead conversation in Chat ([#753](https://github.com/oisin-ee/dogsled/issues/753)) ([f645351](https://github.com/oisin-ee/dogsled/commit/f6453511e91d040b6559b348adfb6d202c113396))
* **ask:** one Ask page for plans and open questions ([#730](https://github.com/oisin-ee/dogsled/issues/730)) ([5e06e07](https://github.com/oisin-ee/dogsled/commit/5e06e07fd77e42b6963fc0de899b519130288342))
* **brand:** add the Trailhead colour roles from the Momokaya palette ([#728](https://github.com/oisin-ee/dogsled/issues/728)) ([739832f](https://github.com/oisin-ee/dogsled/commit/739832f132cbf8cb85a490804925fc54cecb6cd6))
* **ios:** add Trailhead leads, thread, launcher and fleet ([#739](https://github.com/oisin-ee/dogsled/issues/739)) ([f3595ab](https://github.com/oisin-ee/dogsled/commit/f3595aba5b97eb11adbdac9539bb5685a4809976))
* **ios:** add Trailhead tabs, brand roles and Inbox ([#736](https://github.com/oisin-ee/dogsled/issues/736)) ([62198e2](https://github.com/oisin-ee/dogsled/commit/62198e2687b380315107995c0cdad7303544ab32))
* **ios:** align Trailhead phone screens with the approved mocks ([#754](https://github.com/oisin-ee/dogsled/issues/754)) ([a84948e](https://github.com/oisin-ee/dogsled/commit/a84948e91bb104c2acd27b1da8ba383669071b94))
* **ios:** show the lead conversation in Chat ([#752](https://github.com/oisin-ee/dogsled/issues/752)) ([5e092a9](https://github.com/oisin-ee/dogsled/commit/5e092a9a1d38f6ec0b56e9d73cafcfbb2b679929))
* **web:** add the Trailhead rail, lists and phone navigation ([#742](https://github.com/oisin-ee/dogsled/issues/742)) ([4c730bf](https://github.com/oisin-ee/dogsled/commit/4c730bfc3c5ff3fcfd5263e729ff4dc121e6ac87))
* **web:** bring Trailhead screens in line with approved mocks ([#755](https://github.com/oisin-ee/dogsled/issues/755)) ([07bdb25](https://github.com/oisin-ee/dogsled/commit/07bdb25c003887568c8b770cbf00206790027b8e))
* **web:** lay out the Trailhead ask with one decision bar ([#741](https://github.com/oisin-ee/dogsled/issues/741)) ([97c089f](https://github.com/oisin-ee/dogsled/commit/97c089fe53191c0b279fb362a83f57643b270bb3))
* **web:** lay out the Trailhead lead workspace ([#745](https://github.com/oisin-ee/dogsled/issues/745)) ([be8d1e5](https://github.com/oisin-ee/dogsled/commit/be8d1e5b0da702b4802ec4b84f391885c66ca53f))
* **web:** read the Trailhead colour roles in the console stylesheets ([#732](https://github.com/oisin-ee/dogsled/issues/732)) ([a8dde83](https://github.com/oisin-ee/dogsled/commit/a8dde836906f61d2fb650567dee753f2c15736af))
* **web:** ship the Trailhead faces and brand files, and retire the portal roles ([#738](https://github.com/oisin-ee/dogsled/issues/738)) ([a3b1e7a](https://github.com/oisin-ee/dogsled/commit/a3b1e7a76580b2b077d09169c8adef478e8a8589))
* **web:** show the Momo and Kaya mark at the top of the rail ([#747](https://github.com/oisin-ee/dogsled/issues/747)) ([9e7eb35](https://github.com/oisin-ee/dogsled/commit/9e7eb35a0a5ae7486a5cdd6be901f66f10e0ca92))
* **web:** Trailhead New lead, Fleet, and Metrics ([#748](https://github.com/oisin-ee/dogsled/issues/748)) ([c48ac14](https://github.com/oisin-ee/dogsled/commit/c48ac14b31110b1b3fe5bf9ecc2a1c4ca171d210))


### Bug Fixes

* **android:** ship the brand font and marks through template v1.11.0 ([#757](https://github.com/oisin-ee/dogsled/issues/757)) ([890c34d](https://github.com/oisin-ee/dogsled/commit/890c34dcc4c02aefde3b07240bdd6d200d63ee26))
* **diagnostic:** accept a peer's unavailable envelope instead of calling it malformed ([#763](https://github.com/oisin-ee/dogsled/issues/763)) ([49fa88c](https://github.com/oisin-ee/dogsled/commit/49fa88c511a39310e6fb9853e9705ce7c5430ffa))
* **jobs:** take a stopped job's status from its reap, not its spent exit watch ([#743](https://github.com/oisin-ee/dogsled/issues/743)) ([2ed47ee](https://github.com/oisin-ee/dogsled/commit/2ed47eeb1bb8b603aa808ced53fe3a0428656a63))
* **pi:** show why a ticket is queued in Inspect ([#750](https://github.com/oisin-ee/dogsled/issues/750)) ([00870ac](https://github.com/oisin-ee/dogsled/commit/00870acd66849fd89c7510c87ab3df79783c5260))
* **prepare:** settle cancellations whose preparation failed before setup ([#762](https://github.com/oisin-ee/dogsled/issues/762)) ([1677625](https://github.com/oisin-ee/dogsled/commit/16776250c6497a1ef1dad203903f02786c20e22c))
* **web, android:** restore the shell builds on main ([#761](https://github.com/oisin-ee/dogsled/issues/761)) ([bd33be0](https://github.com/oisin-ee/dogsled/commit/bd33be083f18f8d3056145eb1987216d914e46ed))
* **web:** compile the copied toast test and the New lead dialog ([#751](https://github.com/oisin-ee/dogsled/issues/751)) ([e5168b0](https://github.com/oisin-ee/dogsled/commit/e5168b0c81221f3df5520797081c0affaaee9be5))


### Performance Improvements

* **work:** stop unchanged release retries and orphan reply captures from waking observation ([#733](https://github.com/oisin-ee/dogsled/issues/733)) ([90bcc90](https://github.com/oisin-ee/dogsled/commit/90bcc90545688458794ce421eb66e0e7c50a42b6))

## [0.53.0](https://github.com/oisin-ee/dogsled/compare/v0.52.0...v0.53.0) (2026-12-09)


### Features

* **ios:** pair by entering the pairing link ([#712](https://github.com/oisin-ee/dogsled/issues/712)) ([a320063](https://github.com/oisin-ee/dogsled/commit/a320063a34f1d2cb116eaa6a280f4576baad4fee))


### Bug Fixes

* **ios:** send the live socket Host with its port ([#718](https://github.com/oisin-ee/dogsled/issues/718)) ([c7ccfe6](https://github.com/oisin-ee/dogsled/commit/c7ccfe692d26c775bf67f19421f8751cd13bb96d))
* **store:** shrink the WAL file after a burst of writes ([#717](https://github.com/oisin-ee/dogsled/issues/717)) ([eea21b0](https://github.com/oisin-ee/dogsled/commit/eea21b0fe2749e290a782da461463fd2fe4767e0))


### Performance Improvements

* **service:** stop clock, watchdog, and checkout bookkeeping from waking observation ([#713](https://github.com/oisin-ee/dogsled/issues/713)) ([f9b4cca](https://github.com/oisin-ee/dogsled/commit/f9b4ccacafae68a20721232e3fb2e2941e0bf625))
* **work:** stop admission attempts without room from waking observation ([#721](https://github.com/oisin-ee/dogsled/issues/721)) ([de0f27a](https://github.com/oisin-ee/dogsled/commit/de0f27afdf358c32677866c91196488dba9f2657))

## [0.52.0](https://github.com/oisin-ee/dogsled/compare/v0.51.0...v0.52.0) (2026-12-09)


### Features

* **close:** the owner's close of a lead closes and prunes all its work ([#701](https://github.com/oisin-ee/dogsled/issues/701)) ([bbfbc3a](https://github.com/oisin-ee/dogsled/commit/bbfbc3a66b8b3e62620114f9812ed72aa7caf119))
* **ios:** upload signed builds to internal TestFlight ([#708](https://github.com/oisin-ee/dogsled/issues/708)) ([181bf59](https://github.com/oisin-ee/dogsled/commit/181bf59f2ee1eba9c10604f603ed397d03e8f82e))


### Bug Fixes

* **branches:** stop leftover branches piling up and list them in a toolbar error ([#697](https://github.com/oisin-ee/dogsled/issues/697)) ([2d5aba1](https://github.com/oisin-ee/dogsled/commit/2d5aba1d1773feb5c1e8230a3ed06e7d39e65a68))
* **jobs:** stop a job's process group while its leader reserves the group ID ([#710](https://github.com/oisin-ee/dogsled/issues/710)) ([39d7880](https://github.com/oisin-ee/dogsled/commit/39d7880a3c32d6fecf83dc5bea22ba4bf927981e))
* **launch:** a later launch in another terminal replaces a reused pane's earlier launch ([#707](https://github.com/oisin-ee/dogsled/issues/707)) ([d88fbd7](https://github.com/oisin-ee/dogsled/commit/d88fbd727640cd0f6f929d3ff5eee778a0376497))
* **observation:** publish each status record once ([#703](https://github.com/oisin-ee/dogsled/issues/703)) ([eaa5b33](https://github.com/oisin-ee/dogsled/commit/eaa5b33a0f43952ad7dbbefd788d3e7863f29924))
* **observation:** wait for the Herdr reconcile pass in the observer fixture ([#704](https://github.com/oisin-ee/dogsled/issues/704)) ([79cfd0f](https://github.com/oisin-ee/dogsled/commit/79cfd0fc7c3e8cebb0a07395bd4c9d8dfd843b31))
* **observation:** write only changed peer rows and wake on lane failures only ([#702](https://github.com/oisin-ee/dogsled/issues/702)) ([61317c1](https://github.com/oisin-ee/dogsled/commit/61317c11bb8065e23bea61a1bfc3b63493038705))
* **service:** skip intervals that a slow observation pass overran ([#711](https://github.com/oisin-ee/dogsled/issues/711)) ([b7905ef](https://github.com/oisin-ee/dogsled/commit/b7905ef5225dcd696e25e7b533bdf757baf8a138))


### Performance Improvements

* **observation:** publish host history apart from host facts ([#706](https://github.com/oisin-ee/dogsled/issues/706)) ([a328435](https://github.com/oisin-ee/dogsled/commit/a328435d63e50d13b6a6d268f9852769249577bb))
* **store:** write host rows only when their value changes ([#709](https://github.com/oisin-ee/dogsled/issues/709)) ([9807335](https://github.com/oisin-ee/dogsled/commit/98073354155c8901953c4234788b0675abbba2a5))

## [0.51.0](https://github.com/oisin-ee/dogsled/compare/v0.50.0...v0.51.0) (2026-12-09)


### Features

* dismiss Needs you items without replying ([#693](https://github.com/oisin-ee/dogsled/issues/693)) ([e9d4d70](https://github.com/oisin-ee/dogsled/commit/e9d4d70c036992897d26041dc320439978ecf70a))
* **loaders:** animate Momo and Kaya on the Sled Run with a rig of moving parts ([#696](https://github.com/oisin-ee/dogsled/issues/696)) ([6107dd6](https://github.com/oisin-ee/dogsled/commit/6107dd64fe74548abe1e0140d45e6d6f555101bd))
* **loaders:** replace text loaders with the Momo and Kaya Sled Run loader ([#691](https://github.com/oisin-ee/dogsled/issues/691)) ([395010d](https://github.com/oisin-ee/dogsled/commit/395010d4ada059518bc072965dbabbb0fdca49e0))
* **native:** move the iOS and Android shells to the Dogsled app ([#681](https://github.com/oisin-ee/dogsled/issues/681)) ([95ada3c](https://github.com/oisin-ee/dogsled/commit/95ada3cb21abc536858bcd300d4fb5de54335d71))
* **portal:** keep composing while leads start in the sidebar ([a2a801d](https://github.com/oisin-ee/dogsled/commit/a2a801d9757e3aaf5b3d76ec470f899e83acd64e))
* **portal:** keep composing while leads start in the sidebar ([1b9f9dc](https://github.com/oisin-ee/dogsled/commit/1b9f9dc64aa90bd644553866127e8b20ae66a5d4))
* **portal:** list Pi slash commands and skills in the composer ([ed9b68c](https://github.com/oisin-ee/dogsled/commit/ed9b68ca49e4109befc582ca2b95117c294e1fcb))
* **portal:** list Pi slash commands and skills in the composer ([2a79d8a](https://github.com/oisin-ee/dogsled/commit/2a79d8acc16464e6af9afef8d92c1f5c18fd0241))


### Bug Fixes

* **close:** resolve reused panes by current terminal ([#665](https://github.com/oisin-ee/dogsled/issues/665)) ([4129ffb](https://github.com/oisin-ee/dogsled/commit/4129ffbf7cdcc03d1eac4838b238fb86197de807))
* **ios:** expand the approved origin in the release check ([#692](https://github.com/oisin-ee/dogsled/issues/692)) ([5fb46ca](https://github.com/oisin-ee/dogsled/commit/5fb46cad65d3a0546aa80e4a55eff0452945f8ed))
* **launch:** keep open launches on a changed terminal ([#685](https://github.com/oisin-ee/dogsled/issues/685)) ([28c6a7a](https://github.com/oisin-ee/dogsled/commit/28c6a7ae2f5232843fd9b8a16bd1035a94030960))
* **repo:** keep Rust builds out of the commit hook ([#672](https://github.com/oisin-ee/dogsled/issues/672)) ([2a3b7f4](https://github.com/oisin-ee/dogsled/commit/2a3b7f46b8c1e756f7ddd6dcde3e092662f0993a))
* **web:** keep a waiting lead's name beside a large team ([#668](https://github.com/oisin-ee/dogsled/issues/668)) ([64ce0a4](https://github.com/oisin-ee/dogsled/commit/64ce0a4f18b5df73fad182587371a587f35e6995))

## [0.50.0](https://github.com/oisin-ee/dogsled/compare/v0.49.0...v0.50.0) (2026-12-08)


### Features

* **web:** pair a device instead of signing in ([#653](https://github.com/oisin-ee/dogsled/issues/653)) ([094f014](https://github.com/oisin-ee/dogsled/commit/094f014ac66c462a0dd4966e570b63efa47752b2))


### Bug Fixes

* **leads:** deliver draft images to the selected host before launch ([#659](https://github.com/oisin-ee/dogsled/issues/659)) ([ef95aa9](https://github.com/oisin-ee/dogsled/commit/ef95aa9f33ef5cbb80735f053967ed8f2da73161))

## [0.49.0](https://github.com/oisin-ee/dogsled/compare/v0.48.0...v0.49.0) (2026-12-07)


### Features

* **host-store:** answer exact mark and owner-close checks ([#649](https://github.com/oisin-ee/dogsled/issues/649)) ([3e8c9a3](https://github.com/oisin-ee/dogsled/commit/3e8c9a3b555d9cd79eae399a4a8651b7c2343571))
* **pair:** add device pairing records and the dogsled pair command ([#644](https://github.com/oisin-ee/dogsled/issues/644)) ([c2f1e37](https://github.com/oisin-ee/dogsled/commit/c2f1e37655a3e6c27f5597092615f1993ee35f66))
* **watchdog:** tell a job's owner its exit status when the job ends ([#657](https://github.com/oisin-ee/dogsled/issues/657)) ([88c1432](https://github.com/oisin-ee/dogsled/commit/88c14327dbe8e95bdc2426da6972fc89cabac73f))
* **web:** serve paired devices on a direct tailnet entrance ([#650](https://github.com/oisin-ee/dogsled/issues/650)) ([434041c](https://github.com/oisin-ee/dogsled/commit/434041caba5303e97a52da6cd8a2a409b604c9a6))


### Bug Fixes

* **admission:** lock only actionable closed items ([#648](https://github.com/oisin-ee/dogsled/issues/648)) ([b93c31c](https://github.com/oisin-ee/dogsled/commit/b93c31c115a3adf78709d36379df28f5605f99c0))
* **service:** start and record lanes without waiting for a publication ([#658](https://github.com/oisin-ee/dogsled/issues/658)) ([b9dd722](https://github.com/oisin-ee/dogsled/commit/b9dd7220ce973f3c17f7e27dad8f152da1dce80a))

## [0.48.0](https://github.com/oisin-ee/dogsled/compare/v0.47.2...v0.48.0) (2026-12-05)


### Features

* **core:** load, annotate and decide plan reviews ([#610](https://github.com/oisin-ee/dogsled/issues/610)) ([5c874b0](https://github.com/oisin-ee/dogsled/commit/5c874b0d170a8a4a7ed3f9b13e4052169a745e9e))
* **core:** own the lead start, settings, switches and metrics ([#623](https://github.com/oisin-ee/dogsled/issues/623)) ([b2dcf7f](https://github.com/oisin-ee/dogsled/commit/b2dcf7fb5bbe38eb625f4724010d661f1be11c72))
* **core:** project a lead's team and guard the repository actions ([#615](https://github.com/oisin-ee/dogsled/issues/615)) ([26be90b](https://github.com/oisin-ee/dogsled/commit/26be90b7b99f39c4ece78ac80b188b2a5f6968b7))
* **core:** project the selected thread and send owner messages ([#612](https://github.com/oisin-ee/dogsled/issues/612)) ([2fe2d84](https://github.com/oisin-ee/dogsled/commit/2fe2d840f0da8e7d16cfd93b42ea36c0705ed58f))
* **dogsled:** serve the apps/web shell on both entrances ([#629](https://github.com/oisin-ee/dogsled/issues/629)) ([94ec9a2](https://github.com/oisin-ee/dogsled/commit/94ec9a2b8fc3977bd9906d00d82f2d0dab8d632d))
* **observation:** read a peer's history over the held channel ([#641](https://github.com/oisin-ee/dogsled/issues/641)) ([fdda661](https://github.com/oisin-ee/dogsled/commit/fdda6611c5a382f3a7170e85f93e33925e799c50))
* **observation:** read retained history from the store in pages ([#626](https://github.com/oisin-ee/dogsled/issues/626)) ([18a1891](https://github.com/oisin-ee/dogsled/commit/18a189160a5fc33041bb89171a3e636abba32784))
* **observation:** serve history reads on the local socket ([#639](https://github.com/oisin-ee/dogsled/issues/639)) ([36f9878](https://github.com/oisin-ee/dogsled/commit/36f9878ecdcbea668f9f77cc193f1cc8c91dd861))
* **web:** answer questions and prompts in the thread ([#589](https://github.com/oisin-ee/dogsled/issues/589)) ([8ac15a3](https://github.com/oisin-ee/dogsled/commit/8ac15a3c6c662ad695fc07b15e98904e00b718be))
* **web:** read, annotate and decide plans in the review screen ([#611](https://github.com/oisin-ee/dogsled/issues/611)) ([b13f7d3](https://github.com/oisin-ee/dogsled/commit/b13f7d3ba7db1994e288211879d37315adde7c2a))
* **web:** show a lead's team, PRs, files, todos and decisions ([#617](https://github.com/oisin-ee/dogsled/issues/617)) ([4942a7c](https://github.com/oisin-ee/dogsled/commit/4942a7c149fd6071a7506abd2b8679929abf308d))
* **web:** show the thread and send messages from its composer ([#614](https://github.com/oisin-ee/dogsled/issues/614)) ([a08c049](https://github.com/oisin-ee/dogsled/commit/a08c04998aad7fb7d423e3cd09a9206d2d727f99))
* **web:** start a lead from Home and show settings, switches and metrics ([#628](https://github.com/oisin-ee/dogsled/issues/628)) ([ac687f0](https://github.com/oisin-ee/dogsled/commit/ac687f02a6a008ea77e49ceee420dfc89baaa818))


### Bug Fixes

* **core:** keep a review note when its quote cannot reach the draft, and read a review once ([#613](https://github.com/oisin-ee/dogsled/issues/613)) ([3ec661f](https://github.com/oisin-ee/dogsled/commit/3ec661fd60f7a29dd0372156464b9bec7d8891ec))
* **core:** keep failed reads visible and recoverable ([#633](https://github.com/oisin-ee/dogsled/issues/633)) ([f25a94d](https://github.com/oisin-ee/dogsled/commit/f25a94d29d6a97ac7e3883223350ad7603566d50))
* **dogsled:** reclaim landed build output and resolve a host by its own name ([#622](https://github.com/oisin-ee/dogsled/issues/622)) ([40a76e6](https://github.com/oisin-ee/dogsled/commit/40a76e659e35380ec72b36558ab788aa00196caa))
* **mcp:** serve each call with the newest installed build ([#606](https://github.com/oisin-ee/dogsled/issues/606)) ([ba9003b](https://github.com/oisin-ee/dogsled/commit/ba9003b45df5d9ae9b0617610af2e05585f0ed17))
* **web:** keep a long lead title on one line in the desktop header ([#632](https://github.com/oisin-ee/dogsled/issues/632)) ([afbd3ca](https://github.com/oisin-ee/dogsled/commit/afbd3cae9ea491f48771b1a4b04cf38c1c40b5bf))
* **web:** keep a recorded time when the browser cannot format it ([#627](https://github.com/oisin-ee/dogsled/issues/627)) ([1273602](https://github.com/oisin-ee/dogsled/commit/12736022b0785e652b0f9e04d68e6eb6938fd0a6))
* **web:** keep attached-image thumbnails across a layout change ([#616](https://github.com/oisin-ee/dogsled/issues/616)) ([980489f](https://github.com/oisin-ee/dogsled/commit/980489fdc33eb36c250f9c10b0f9becdeaf09bcc))
* **web:** keep selection context and visible prompt choices ([#630](https://github.com/oisin-ee/dogsled/issues/630)) ([0e18502](https://github.com/oisin-ee/dogsled/commit/0e1850223dd0555c0c8192f1ef1b48810f9ad129))
* **web:** plain lead previews, one error alert, compact later items and full phone labels ([#638](https://github.com/oisin-ee/dogsled/issues/638)) ([a7d4dbb](https://github.com/oisin-ee/dogsled/commit/a7d4dbbbc73933c8caf94af594c6397f9fd13eda))
* **web:** resolve old bookmarks from the published inbox ([#631](https://github.com/oisin-ee/dogsled/issues/631)) ([0bb0de6](https://github.com/oisin-ee/dogsled/commit/0bb0de68993fda39a9ad486214a831c469c267c1))


### Performance Improvements

* **admission:** read only due tickets in one pass ([#620](https://github.com/oisin-ee/dogsled/issues/620)) ([09d41b2](https://github.com/oisin-ee/dogsled/commit/09d41b256a590fe3d02626efa6cb339141a1a3f0))
* **preservation:** normalize only the paths that differ from HEAD ([#621](https://github.com/oisin-ee/dogsled/issues/621)) ([a57b58b](https://github.com/oisin-ee/dogsled/commit/a57b58bcd6012876f4cd2b2569a4743f21e351c2))

## [0.47.2](https://github.com/oisin-ee/dogsled/compare/v0.47.1...v0.47.2) (2026-12-03)


### Bug Fixes

* **close:** withdraw a preservation operation that can never resume ([#595](https://github.com/oisin-ee/dogsled/issues/595)) ([bcfb6e4](https://github.com/oisin-ee/dogsled/commit/bcfb6e4b9602b338dd6f935978a728b5afacfe8c))
* **moon:** run the Dogsled format tasks with the pinned oxfmt ([#596](https://github.com/oisin-ee/dogsled/issues/596)) ([2777b8f](https://github.com/oisin-ee/dogsled/commit/2777b8f288ae278cc0ad35de4baece1f768be5ec))
* **place:** continue branches from their current origin tip ([#594](https://github.com/oisin-ee/dogsled/issues/594)) ([1eb2a34](https://github.com/oisin-ee/dogsled/commit/1eb2a344226ab12f574630670adac691333d3533))
* **service:** keep the sockets alive under file-descriptor pressure ([#601](https://github.com/oisin-ee/dogsled/issues/601)) ([98ed88a](https://github.com/oisin-ee/dogsled/commit/98ed88aa2d66e4034c35d730065a6b461e5cd8a5))

## [0.47.1](https://github.com/oisin-ee/dogsled/compare/v0.47.0...v0.47.1) (2026-12-03)


### Bug Fixes

* **inbox:** answer an empty claim without the done lock ([#592](https://github.com/oisin-ee/dogsled/issues/592)) ([e6df08f](https://github.com/oisin-ee/dogsled/commit/e6df08f4dd3ee3d18efa0d8b5ed5fba50b86ed80))
* **status:** count a ticket inside an admission pass as queued ([#591](https://github.com/oisin-ee/dogsled/issues/591)) ([f6515f4](https://github.com/oisin-ee/dogsled/commit/f6515f4edada960f81cbfa316f6472e140011ee1))

## [0.47.0](https://github.com/oisin-ee/dogsled/compare/v0.46.0...v0.47.0) (2026-12-03)


### Features

* **api:** publish a gateway image with each release ([#576](https://github.com/oisin-ee/dogsled/issues/576)) ([5cb46ac](https://github.com/oisin-ee/dogsled/commit/5cb46acf78298adba8ca830b7666fdf69fc1d54d))
* **close:** the service finishes a slow close and tells the owner ([#568](https://github.com/oisin-ee/dogsled/issues/568)) ([05f1901](https://github.com/oisin-ee/dogsled/commit/05f1901360c40cbd4259228a0ec3c769228652de))
* **core:** add the Dogsled app with session, board read and the live protocol ([#555](https://github.com/oisin-ee/dogsled/issues/555)) ([36b1f2f](https://github.com/oisin-ee/dogsled/commit/36b1f2f4f20595ac9f59fb3f142320a399a92bbc))
* **core:** answer questions and terminal prompts ([#583](https://github.com/oisin-ee/dogsled/issues/583)) ([c502cac](https://github.com/oisin-ee/dogsled/commit/c502cac2d9861759f23395a2ed636101969102fe))
* **core:** project Home from the live publications ([#579](https://github.com/oisin-ee/dogsled/issues/579)) ([7ba13cc](https://github.com/oisin-ee/dogsled/commit/7ba13cc2ae9da0c521d36502e532f1bae71e573b))
* **dev:** sign in against a disposable published board in the dev stack ([#572](https://github.com/oisin-ee/dogsled/issues/572)) ([33c2216](https://github.com/oisin-ee/dogsled/commit/33c2216fc775304b9763f551ce6de72574f29101))
* **dogsled:** one request ID addresses a child or job in every verb ([#575](https://github.com/oisin-ee/dogsled/issues/575)) ([8967aa2](https://github.com/oisin-ee/dogsled/commit/8967aa2ad1a63d3b50ccfe466e76802064aaa9a3))
* **gateway:** forward an owner's requests and live socket to dogsled web ([#554](https://github.com/oisin-ee/dogsled/issues/554)) ([69c32a4](https://github.com/oisin-ee/dogsled/commit/69c32a4df8da324fa926e8204e002a725e681e27))
* **launch:** carry files with run ([#582](https://github.com/oisin-ee/dogsled/issues/582)) ([a2a83d9](https://github.com/oisin-ee/dogsled/commit/a2a83d99c44fd327456e0cf4b5a56f16a4eea0f9))
* **metrics:** report tool failure causes and child endings ([#546](https://github.com/oisin-ee/dogsled/issues/546)) ([c13c3a5](https://github.com/oisin-ee/dogsled/commit/c13c3a5e796a08fbf196f054baf6ea2835a3999c))
* **portal:** open starting leads in the sidebar and choose their host ([c6ca56a](https://github.com/oisin-ee/dogsled/commit/c6ca56ab172450ba742a59ac272b61dc0a8dc9d8))
* **portal:** open starting leads in the sidebar and choose their host ([207d84d](https://github.com/oisin-ee/dogsled/commit/207d84dc92f504144bd642e66cef488070f5e67d))
* **portal:** publish host meter identity and sample time ([3d98df7](https://github.com/oisin-ee/dogsled/commit/3d98df751e432c1c52c88de61f369042a4a7cc96))
* **portal:** show delayed host reads on existing CPU meters ([85eef6e](https://github.com/oisin-ee/dogsled/commit/85eef6ef3a4c361ce9727a9daa1528fed2b50a8c))
* **portal:** show host delays on existing CPU meters ([e180636](https://github.com/oisin-ee/dogsled/commit/e1806365f678c23d9b21b7b67d5bf4d208361ede))
* **repo:** adopt the momokaya template baseline ([#550](https://github.com/oisin-ee/dogsled/issues/550)) ([f1b9f6d](https://github.com/oisin-ee/dogsled/commit/f1b9f6d427735ac230621a7fd5fc850b6c4ca48a))
* **units:** retry an open worker unit in one spawn call ([#585](https://github.com/oisin-ee/dogsled/issues/585)) ([f6acecd](https://github.com/oisin-ee/dogsled/commit/f6acecd080af2ddbbb586979c192126e1009d0f5))
* **web:** add an opt-in token-only gateway entrance ([#539](https://github.com/oisin-ee/dogsled/issues/539)) ([af7c6a7](https://github.com/oisin-ee/dogsled/commit/af7c6a79194c7f8b6e8f0f4e98a32975126dbf03))
* **web:** add the components, routes and the empty frame of the new shell ([#562](https://github.com/oisin-ee/dogsled/issues/562)) ([db54474](https://github.com/oisin-ee/dogsled/commit/db5447476b101eed0496066d54c9e772cbeea117))
* **web:** add the console tokens and assets to the new shell ([#559](https://github.com/oisin-ee/dogsled/issues/559)) ([bf29784](https://github.com/oisin-ee/dogsled/commit/bf29784584586d5579c56e39ccd169916cb7850c))
* **web:** retry checks for individual peers ([b7b3392](https://github.com/oisin-ee/dogsled/commit/b7b33928a85f39a4b6866b742555f15f1bbc52ac))
* **web:** run the Dogsled core in the browser with sign-in and the live socket ([#573](https://github.com/oisin-ee/dogsled/issues/573)) ([9f673cc](https://github.com/oisin-ee/dogsled/commit/9f673cc499948acef1516abf2d920740915cbbdf))
* **web:** serve the new shell on the gateway entrance ([#566](https://github.com/oisin-ee/dogsled/issues/566)) ([7390199](https://github.com/oisin-ee/dogsled/commit/7390199b73e85037a37d7ea903b7b4e233911fd8))
* **web:** show Home in the new frame ([#584](https://github.com/oisin-ee/dogsled/issues/584)) ([6221b31](https://github.com/oisin-ee/dogsled/commit/6221b31256af9d3b07df5b8ffa5b935b068863f6))


### Bug Fixes

* **ci:** give the rust jobs room for a cold tool cache ([#564](https://github.com/oisin-ee/dogsled/issues/564)) ([79ea8ad](https://github.com/oisin-ee/dogsled/commit/79ea8adc8f8a99ee6c53934a54b2dc07ebeb9807))
* **cleanup:** reclaim idle build output when the host is low on disk ([#574](https://github.com/oisin-ee/dogsled/issues/574)) ([99f8ac8](https://github.com/oisin-ee/dogsled/commit/99f8ac8d23cf7c235b37b3d9f73456fc59a8d315))
* **cli:** accept hyphen-leading end-turn messages ([5850319](https://github.com/oisin-ee/dogsled/commit/5850319927308c0a2edd16f9154ee55f30b44fb9))
* **cli:** accept hyphen-leading end-turn messages ([e7cd74d](https://github.com/oisin-ee/dogsled/commit/e7cd74d46ed1873d47e88b4a40c0e9dad7c43de3))
* **cli:** accept hyphen-leading end-turn messages ([#535](https://github.com/oisin-ee/dogsled/issues/535)) ([5850319](https://github.com/oisin-ee/dogsled/commit/5850319927308c0a2edd16f9154ee55f30b44fb9))
* **close:** replay a saved close and name the holder and next command of a refusal ([#549](https://github.com/oisin-ee/dogsled/issues/549)) ([8f69c85](https://github.com/oisin-ee/dogsled/commit/8f69c85bdf2240a954c7a961a7505b26ed06b8d3))
* **contract:** keep the Codex launch line inside its budget again ([1813945](https://github.com/oisin-ee/dogsled/commit/181394531537a4391e60ae8b92e424aae56b6d53))
* **done:** keep a pending ask until it is answered, rejected, withdrawn, or replaced ([#561](https://github.com/oisin-ee/dogsled/issues/561)) ([3ec31d6](https://github.com/oisin-ee/dogsled/commit/3ec31d691cb5bfa9645af4bc320c642496e472ad))
* **handoff:** reject done before a worker seals its unit ([#534](https://github.com/oisin-ee/dogsled/issues/534)) ([f566414](https://github.com/oisin-ee/dogsled/commit/f56641481c3d33b47187a9629cf1ec9d97325d59))
* **lifecycle:** require evidence before scheduling cleanup and release ([#533](https://github.com/oisin-ee/dogsled/issues/533)) ([e8474be](https://github.com/oisin-ee/dogsled/commit/e8474be841c8d7404c41445b9693c6d7a4ee4001))
* **observation:** release fleet frames before subscription waits ([#531](https://github.com/oisin-ee/dogsled/issues/531)) ([1f4bc21](https://github.com/oisin-ee/dogsled/commit/1f4bc21376812152c9eb60321711bf84f59ae52c))
* **portal:** distinguish a requested check from a completed one ([4902edd](https://github.com/oisin-ee/dogsled/commit/4902eddc9d8a3c32c04647874fc56a9bd93ef292))
* **portal:** fence stale agent reads and recover without repeating writes ([a3738a8](https://github.com/oisin-ee/dogsled/commit/a3738a8836dfbd66f1fc22780a188cdb30b04a48))
* **portal:** keep plan reviews and questions in the existing tab ([03fa839](https://github.com/oisin-ee/dogsled/commit/03fa8399afdc1fbeedace531493180153a43f578))
* **portal:** keep plan reviews and questions in the existing tab ([f1f9fbd](https://github.com/oisin-ee/dogsled/commit/f1f9fbd44002f33156483633875f06849dbea056))
* **portal:** preserve in-flight drafts and fence host controls ([342be31](https://github.com/oisin-ee/dogsled/commit/342be3197961b362c0d3dcebe5980d0a078fdd1e))
* **portal:** remove the Answer button from question cards ([#542](https://github.com/oisin-ee/dogsled/issues/542)) ([95c6290](https://github.com/oisin-ee/dogsled/commit/95c62901e582dbda9a14f3fedd61cffe8f3cdd81))
* **prepare:** fetch origin base before resolving it ([#567](https://github.com/oisin-ee/dogsled/issues/567)) ([7fb08b0](https://github.com/oisin-ee/dogsled/commit/7fb08b01aec1e93d234c3c61ef6d927480380fc9))
* **spawn:** derive the unit repository and name the fix for a repeat dispatch ([#545](https://github.com/oisin-ee/dogsled/issues/545)) ([ec90190](https://github.com/oisin-ee/dogsled/commit/ec9019094cce0616d442d539f03904559ac77dab))

## [0.46.0](https://github.com/oisin-ee/dogsled/compare/v0.45.1...v0.46.0) (2026-12-01)


### Features

* end_turn ask posts its form, and the portal shows each end state as a glyph ([#521](https://github.com/oisin-ee/dogsled/issues/521)) ([d9cc244](https://github.com/oisin-ee/dogsled/commit/d9cc244b23d5392008e1398ebaaedd39d1c77360))


### Bug Fixes

* **ci:** install only the pinned moon ([#527](https://github.com/oisin-ee/dogsled/issues/527)) ([a715022](https://github.com/oisin-ee/dogsled/commit/a715022cf90ff054082de493959b8e0ea558ec86))
* **ci:** install Rust with rustup before proto runs ([#529](https://github.com/oisin-ee/dogsled/issues/529)) ([586cfc7](https://github.com/oisin-ee/dogsled/commit/586cfc7203da18d950df72333319e4ace4acff85))
* **contract:** keep the Codex launch line inside its budget ([#525](https://github.com/oisin-ee/dogsled/issues/525)) ([cc6e5b0](https://github.com/oisin-ee/dogsled/commit/cc6e5b0c2ef22c9901d71d62ebbc73476f2dc1cc))
* **shell:** reap an exiting leader before Darwin's group check ([#530](https://github.com/oisin-ee/dogsled/issues/530)) ([fe0fd99](https://github.com/oisin-ee/dogsled/commit/fe0fd99a35f2d5e0808ae7d3df2094110c42be18))

## [0.45.1](https://github.com/oisin-ee/dogsled/compare/v0.45.0...v0.45.1) (2026-11-30)


### Bug Fixes

* **holds:** a lead started on another host is not a hold at its origin ([#513](https://github.com/oisin-ee/dogsled/issues/513)) ([855de8b](https://github.com/oisin-ee/dogsled/commit/855de8b973f5e4297df648119da9a2a12da875ee))
* **holds:** attribute a lead routed elsewhere by its placement selection ([#518](https://github.com/oisin-ee/dogsled/issues/518)) ([fb981ae](https://github.com/oisin-ee/dogsled/commit/fb981ae28389bc009231743ca1004e268faeb9dc))
* **observation:** a branch inside its merged pull request is not a decision ([#512](https://github.com/oisin-ee/dogsled/issues/512)) ([f40bc91](https://github.com/oisin-ee/dogsled/commit/f40bc91ad030e0eeb0476e5dc3ade512ce55d697))
* **portal:** keep a session's thread to its own conversation ([#510](https://github.com/oisin-ee/dogsled/issues/510)) ([492f960](https://github.com/oisin-ee/dogsled/commit/492f960e44d441b104129d2deaa0d25fd1f11b8f))
* **portal:** keep leads in their repository while requests wait ([#515](https://github.com/oisin-ee/dogsled/issues/515)) ([4f30993](https://github.com/oisin-ee/dogsled/commit/4f30993399f0f1550b54493e15f3f6c5436e113a))
* **status:** group resource holds and count ended jobs ([#517](https://github.com/oisin-ee/dogsled/issues/517)) ([8b49186](https://github.com/oisin-ee/dogsled/commit/8b49186b06607ce43810782df79b5029c383035f))
* **units:** release worker units a provider gave up before release markers ([#514](https://github.com/oisin-ee/dogsled/issues/514)) ([284738e](https://github.com/oisin-ee/dogsled/commit/284738e9455f44f991574bf18ed2f478c8b7df74))
* **units:** satisfy the result-state assertion lint in the release marker test ([02315db](https://github.com/oisin-ee/dogsled/commit/02315dbd39d58b298bd81440690d430285ae7cc2))

## [0.45.0](https://github.com/oisin-ee/dogsled/compare/v0.44.0...v0.45.0) (2026-11-30)


### Features

* **close:** run an interrupted teardown again on request ([#506](https://github.com/oisin-ee/dogsled/issues/506)) ([cddb7c8](https://github.com/oisin-ee/dogsled/commit/cddb7c807244a7d6d51900ca08d13a7c94b1a6d0))
* **lifecycle:** keep each lead's team history past item expiry ([#477](https://github.com/oisin-ee/dogsled/issues/477)) ([011b66a](https://github.com/oisin-ee/dogsled/commit/011b66aa7a3f3755bb95d5c85f7f234b8cfbbc61))
* **observation:** publish each lead's pull requests from a cached index ([#489](https://github.com/oisin-ee/dogsled/issues/489)) ([9cf3ea0](https://github.com/oisin-ee/dogsled/commit/9cf3ea0d79b23b3b71378912a93bbeb7858ce8c9))
* **observation:** publish lead teams, landing receipts and repository decisions ([#493](https://github.com/oisin-ee/dogsled/issues/493)) ([ff81443](https://github.com/oisin-ee/dogsled/commit/ff8144351b949c67939ccfeb324dd6f7e250cde8))
* **pi:** drive provider release markers from the bridge ([#481](https://github.com/oisin-ee/dogsled/issues/481)) ([aa5f395](https://github.com/oisin-ee/dogsled/commit/aa5f3950466565b398de3fb91c7f038b62cc2cef))
* **portal:** draw lead work: lead rows, Team and PRs tabs, receipts and decisions ([#499](https://github.com/oisin-ee/dogsled/issues/499)) ([09ccc46](https://github.com/oisin-ee/dogsled/commit/09ccc46d6b09837a076a97e7059ff99dbf5b158f))
* **portal:** drop a peer-recorded branch through its own host ([#504](https://github.com/oisin-ee/dogsled/issues/504)) ([6034e4e](https://github.com/oisin-ee/dogsled/commit/6034e4eb2fe7e43fd3843e9ca30e3977e90bb6f7))
* **portal:** show each lead's last reply in the sidebar ([#502](https://github.com/oisin-ee/dogsled/issues/502)) ([83cf931](https://github.com/oisin-ee/dogsled/commit/83cf93130bdf4cd10f948989c2d11dfd6adc8616))
* **todo:** record durable provider release markers ([#479](https://github.com/oisin-ee/dogsled/issues/479)) ([1a1a153](https://github.com/oisin-ee/dogsled/commit/1a1a153443cd34e90af840557032e168b045b713))
* **unit:** accept provider release markers with dogsled unit release ([#484](https://github.com/oisin-ee/dogsled/issues/484)) ([1c346b0](https://github.com/oisin-ee/dogsled/commit/1c346b00ec8d291066ca593199a4215c6e4d7f0c))


### Bug Fixes

* accept replayed registrations and keep reading older peers ([#483](https://github.com/oisin-ee/dogsled/issues/483)) ([285538d](https://github.com/oisin-ee/dogsled/commit/285538d3a493f8928acefe2da06c1887d54737e7))
* **board:** stop counting holds of finished work as needs you ([#474](https://github.com/oisin-ee/dogsled/issues/474)) ([61af363](https://github.com/oisin-ee/dogsled/commit/61af3637d0f965bebbac6e8a2ad95c45cd4a2e62))
* **lifecycle:** record a job's owner session so its lead is provable ([#498](https://github.com/oisin-ee/dogsled/issues/498)) ([74073e2](https://github.com/oisin-ee/dogsled/commit/74073e2aad3b2deecde2d9050ef4b2241ce21744))
* **lifecycle:** release the holds of finished seeded work ([#475](https://github.com/oisin-ee/dogsled/issues/475)) ([d16ea91](https://github.com/oisin-ee/dogsled/commit/d16ea9187ad52c9e3ddafc5c2189168f9e2d2e77))
* **lifecycle:** retire the records of branches that are gone ([#492](https://github.com/oisin-ee/dogsled/issues/492)) ([ce92748](https://github.com/oisin-ee/dogsled/commit/ce92748e8a7be99491a3f136b94958b78bc3578c))
* **observation:** count a landing's own closed team in its receipt ([#501](https://github.com/oisin-ee/dogsled/issues/501)) ([1ca5103](https://github.com/oisin-ee/dogsled/commit/1ca510383425f6f749af854269a1cf775ecf5bfe))
* **observation:** tell a refused client that serve is at its client limit ([#486](https://github.com/oisin-ee/dogsled/issues/486)) ([382531d](https://github.com/oisin-ee/dogsled/commit/382531de735a457fb6e4749a57c952edbdc39424))
* **store:** record additive changes as a revision so older releases keep the store ([#487](https://github.com/oisin-ee/dogsled/issues/487)) ([a39da5d](https://github.com/oisin-ee/dogsled/commit/a39da5ddcfd084c274aed17d1257df38bbd4187e))


### Performance Improvements

* **board:** take the write lock for cached todos only when they change ([#490](https://github.com/oisin-ee/dogsled/issues/490)) ([ebad483](https://github.com/oisin-ee/dogsled/commit/ebad48334a1517d915eee1de9be132fe2a3a1a03))
* **holds:** decide every request's settlement from one read per table ([#495](https://github.com/oisin-ee/dogsled/issues/495)) ([48dbc8c](https://github.com/oisin-ee/dogsled/commit/48dbc8c1225ad5358f9bd311caec161aeae02576))
* **observation:** compose status views without a JSON round trip ([#505](https://github.com/oisin-ee/dogsled/issues/505)) ([9475838](https://github.com/oisin-ee/dogsled/commit/9475838ed0ef10cc0162fac304e66c92d02cc6fe))
* **observation:** compute owner cleanup findings once per pass ([#503](https://github.com/oisin-ee/dogsled/issues/503)) ([bd0e129](https://github.com/oisin-ee/dogsled/commit/bd0e1294fd04a6ce4636520e7606337084c688f2))
* **observation:** hold one channel per machine for exports, reads and follows ([#476](https://github.com/oisin-ee/dogsled/issues/476)) ([5135419](https://github.com/oisin-ee/dogsled/commit/5135419ad8c77927b07f15d64488d1ef2b6c52d1))
* **observation:** skip composing views when no input changed ([#500](https://github.com/oisin-ee/dogsled/issues/500)) ([3c8dc9f](https://github.com/oisin-ee/dogsled/commit/3c8dc9fc85d20512872bc4984b8b3820c75131ab))
* **portal:** read other machines and their inboxes through the held channel ([#482](https://github.com/oisin-ee/dogsled/issues/482)) ([916bcb2](https://github.com/oisin-ee/dogsled/commit/916bcb2ee6279b34ab16b36e4a16f92e48e058eb))

## [0.44.0](https://github.com/oisin-ee/dogsled/compare/v0.43.3...v0.44.0) (2026-11-29)


### Features

* **autonomy:** refuse and release owner requests ([#456](https://github.com/oisin-ee/dogsled/issues/456)) ([09ac15c](https://github.com/oisin-ee/dogsled/commit/09ac15cf61b8eeb1deeffaaa9f5b895b12de4ab7))
* **autonomy:** resolve and publish agent autonomy ([#454](https://github.com/oisin-ee/dogsled/issues/454)) ([5c04de7](https://github.com/oisin-ee/dogsled/commit/5c04de79036131ecfd42558f5760104262d50281))
* **autonomy:** store switches and record agent decisions ([#451](https://github.com/oisin-ee/dogsled/issues/451)) ([23e54de](https://github.com/oisin-ee/dogsled/commit/23e54dec76c25eb2ebe739f000f94489b7fe677e))
* **leads:** accept a lead start durably and run it in the service ([#464](https://github.com/oisin-ee/dogsled/issues/464)) ([dc14f17](https://github.com/oisin-ee/dogsled/commit/dc14f17db2f9959e2f0506dd08f85aab93aab3c6))
* **portal-types:** add autonomy and decision wire types ([#447](https://github.com/oisin-ee/dogsled/issues/447)) ([c55c4ff](https://github.com/oisin-ee/dogsled/commit/c55c4ff1ce32779ead1ff0880ec80b0548c670c3))
* **portal:** accept a lead start at once and open its thread on Send ([#465](https://github.com/oisin-ee/dogsled/issues/465)) ([1bc998d](https://github.com/oisin-ee/dogsled/commit/1bc998d4dc6e5794ba948e700ff4b61984e6e639))
* **portal:** add autonomy switches and the Decisions tab ([#452](https://github.com/oisin-ee/dogsled/issues/452)) ([405b571](https://github.com/oisin-ee/dogsled/commit/405b571e997754549537c1b649556a7f78927dfb))
* **portal:** apply conversation updates from the live socket ([#461](https://github.com/oisin-ee/dogsled/issues/461)) ([a21662d](https://github.com/oisin-ee/dogsled/commit/a21662d0080c9ad587e89943779bb0bd5aea1fe8))
* **portal:** attach images dropped on the composer ([#441](https://github.com/oisin-ee/dogsled/issues/441)) ([bf5b886](https://github.com/oisin-ee/dogsled/commit/bf5b8861294ba3a28d3d42264dd65e46fb58276c))
* **portal:** carry live updates on one WebSocket per tab ([#450](https://github.com/oisin-ee/dogsled/issues/450)) ([d0e5957](https://github.com/oisin-ee/dogsled/commit/d0e5957ec4a9da70626d24f674025d596638cb37))
* **portal:** send conversation updates on the live socket ([#460](https://github.com/oisin-ee/dogsled/issues/460)) ([bc9f1aa](https://github.com/oisin-ee/dogsled/commit/bc9f1aaf794ed077fa9a09b397a548a3e7d05211))


### Bug Fixes

* **autonomy:** repair the faults of the real run ([#459](https://github.com/oisin-ee/dogsled/issues/459)) ([747fb55](https://github.com/oisin-ee/dogsled/commit/747fb55c3d4e86fcf1029aaae4c7d54a272a22d5))
* **jobs:** let stop end a job whose dispatch failed ([#467](https://github.com/oisin-ee/dogsled/issues/467)) ([2978f48](https://github.com/oisin-ee/dogsled/commit/2978f485dcb974e55d7d9cc20999023d882cd5f1)), closes [#463](https://github.com/oisin-ee/dogsled/issues/463)
* **observation:** name a reply that ends early apart from an oversized frame ([#469](https://github.com/oisin-ee/dogsled/issues/469)) ([c3f910e](https://github.com/oisin-ee/dogsled/commit/c3f910ec57f3880bc7e3442baca4e7acea514e77))
* **portal:** hold one detail subscription per selected local agent ([#462](https://github.com/oisin-ee/dogsled/issues/462)) ([2a73cfb](https://github.com/oisin-ee/dogsled/commit/2a73cfbf0f00879e73e252c0d54b28ae5eb9dfe1))
* **portal:** name the hosts that ignore the autonomy switches ([#455](https://github.com/oisin-ee/dogsled/issues/455)) ([cf57ba3](https://github.com/oisin-ee/dogsled/commit/cf57ba30d1f8ce34c78a05a52083e4df44f8e632))
* **probe:** give the first macOS CPU sample a value ([#471](https://github.com/oisin-ee/dogsled/issues/471)) ([5818878](https://github.com/oisin-ee/dogsled/commit/581887840ef2e8d3b2ab24a01cde5d15309d8b86))


### Performance Improvements

* **observation:** read a transcript when its file changes ([#453](https://github.com/oisin-ee/dogsled/issues/453)) ([046d055](https://github.com/oisin-ee/dogsled/commit/046d05533e1987efa58c9d06a556a43429e90f32))
* **serve:** read Herdr over its socket and sample CPU without a sleep ([#457](https://github.com/oisin-ee/dogsled/issues/457)) ([b10ed7c](https://github.com/oisin-ee/dogsled/commit/b10ed7c01ca5dd8675a23777f159111319ea6bb1))

## [0.43.3](https://github.com/oisin-ee/dogsled/compare/v0.43.2...v0.43.3) (2026-11-26)


### Bug Fixes

* **close:** accept directories an interrupted normalization removed ([#438](https://github.com/oisin-ee/dogsled/issues/438)) ([78346fd](https://github.com/oisin-ee/dogsled/commit/78346fdc66a021ffeaa020482257515aee14934e)), closes [#430](https://github.com/oisin-ee/dogsled/issues/430)

## [0.43.2](https://github.com/oisin-ee/dogsled/compare/v0.43.1...v0.43.2) (2026-11-26)


### Bug Fixes

* **close:** keep ignore rules when resuming a normalization ([#436](https://github.com/oisin-ee/dogsled/issues/436)) ([3c1ef88](https://github.com/oisin-ee/dogsled/commit/3c1ef88da564706392c14a26f235dd1e27f9136a)), closes [#430](https://github.com/oisin-ee/dogsled/issues/430)

## [0.43.1](https://github.com/oisin-ee/dogsled/compare/v0.43.0...v0.43.1) (2026-11-26)


### Bug Fixes

* **close:** resume an interrupted normalization ([#432](https://github.com/oisin-ee/dogsled/issues/432)) ([522032a](https://github.com/oisin-ee/dogsled/commit/522032a4d15ca66397bc62029f73c0dd58a048e9)), closes [#430](https://github.com/oisin-ee/dogsled/issues/430)
* **hosts:** close dead shared ssh connections with keepalives ([#428](https://github.com/oisin-ee/dogsled/issues/428)) ([8e2e415](https://github.com/oisin-ee/dogsled/commit/8e2e415c31e77355b3591d7d6ff3d74c824d8dbc))

## [0.43.0](https://github.com/oisin-ee/dogsled/compare/v0.42.0...v0.43.0) (2026-11-24)


### Features

* **portal:** distinguish Dogsled calls, receipts and incoming messages ([#425](https://github.com/oisin-ee/dogsled/issues/425)) ([9c2f7da](https://github.com/oisin-ee/dogsled/commit/9c2f7da992bdea1dae24896923263d36850e6e06))
* **portal:** show agent messages between work folds, the Dogsled version, and host and model chips ([#421](https://github.com/oisin-ee/dogsled/issues/421)) ([144fd4f](https://github.com/oisin-ee/dogsled/commit/144fd4fb4bed5d9c783eb681b0926a5fcc2fe8fd))


### Bug Fixes

* **plugin:** end the Claude Code run after end_turn ([#424](https://github.com/oisin-ee/dogsled/issues/424)) ([9501db6](https://github.com/oisin-ee/dogsled/commit/9501db64a6bacce280611c2385ad97269f0674e1))
* **portal:** fold text an agent writes after its end_turn reply ([#423](https://github.com/oisin-ee/dogsled/issues/423)) ([bc2e1d1](https://github.com/oisin-ee/dogsled/commit/bc2e1d1c4bd44095eee08219a77b07a5c1733c85))
* **portal:** leave the version out of the observation snapshot ([aad6921](https://github.com/oisin-ee/dogsled/commit/aad6921f36bbb045127429a42f1beb10d03c4120))

## [0.42.0](https://github.com/oisin-ee/dogsled/compare/v0.41.0...v0.42.0) (2026-11-23)


### Features

* cut agent context and report its size in metrics ([#415](https://github.com/oisin-ee/dogsled/issues/415)) ([789ddb2](https://github.com/oisin-ee/dogsled/commit/789ddb2d1d41d2a329b85183e4e3e074434539cd))
* **leads:** name sessions from an AI summary of the opening message ([#410](https://github.com/oisin-ee/dogsled/issues/410)) ([7ebc0b0](https://github.com/oisin-ee/dogsled/commit/7ebc0b06928f8f1fe10081d7ad571f9b6edfc569))
* **prune:** prune one checkout with --path ([#411](https://github.com/oisin-ee/dogsled/issues/411)) ([44d0b62](https://github.com/oisin-ee/dogsled/commit/44d0b62bad7dadae66e1eb2c9f29f4e5c366bf5d))
* **turns:** end every turn with end_turn and keep its message as the reply ([#414](https://github.com/oisin-ee/dogsled/issues/414)) ([89be831](https://github.com/oisin-ee/dogsled/commit/89be831b39acedef400e94361b131c651deef8d3))


### Bug Fixes

* **context:** keep failing service lanes in hook context ([a3387be](https://github.com/oisin-ee/dogsled/commit/a3387be66206055b0d3bc867f22cd65a785254bf))
* **portal:** identify sidebar agents and branches to review ([#409](https://github.com/oisin-ee/dogsled/issues/409)) ([8d8bea6](https://github.com/oisin-ee/dogsled/commit/8d8bea6e1127975f8787f2416183d44b89c77dd8))
* **portal:** show per-turn time in worker rows ([#407](https://github.com/oisin-ee/dogsled/issues/407)) ([a04fc7e](https://github.com/oisin-ee/dogsled/commit/a04fc7e5d22a87dc09fe095965d09fc90a375099))

## [0.41.0](https://github.com/oisin-ee/dogsled/compare/v0.40.0...v0.41.0) (2026-11-20)


### Features

* **portal:** mark unseen idle replies with a blue dot ([#403](https://github.com/oisin-ee/dogsled/issues/403)) ([59d6477](https://github.com/oisin-ee/dogsled/commit/59d6477d34e6777aa65ddb5f0f6c4a6fc0e35bd9))
* **web:** instant send, per-agent drafts, and fast agent switching ([#392](https://github.com/oisin-ee/dogsled/issues/392)) ([f83c46f](https://github.com/oisin-ee/dogsled/commit/f83c46f31cd64140ac88765be0a54ec503ff4b33))
* **web:** restyle the portal as the quiet console ([#401](https://github.com/oisin-ee/dogsled/issues/401)) ([fd0a682](https://github.com/oisin-ee/dogsled/commit/fd0a682c880714a522948e17ee631d1c5706c3b5))


### Bug Fixes

* **checks:** lint the server without bundling the portal ([#402](https://github.com/oisin-ee/dogsled/issues/402)) ([2feec24](https://github.com/oisin-ee/dogsled/commit/2feec2412f8f7d741c7abca44ea1ebd003224881))
* **close:** rerun a failed teardown on the next close ([#397](https://github.com/oisin-ee/dogsled/issues/397)) ([b4cf48e](https://github.com/oisin-ee/dogsled/commit/b4cf48e92992bf08d6b53435d25ea92c5b7e36cb))
* **close:** skip ignored paths, settle refused jobs, and retry failed teardowns ([#395](https://github.com/oisin-ee/dogsled/issues/395)) ([4366ff8](https://github.com/oisin-ee/dogsled/commit/4366ff8d459fbc4e14fbbbecfbc9151b8e1fd918))
* **observation:** capture pane detail when its live activity changes ([#391](https://github.com/oisin-ee/dogsled/issues/391)) ([1062594](https://github.com/oisin-ee/dogsled/commit/1062594fca4b5eb15c4e61fb4ea9eb3c8c02c413))
* **pi:** keep an interview waiting across a dogsled serve restart ([#393](https://github.com/oisin-ee/dogsled/issues/393)) ([721da4d](https://github.com/oisin-ee/dogsled/commit/721da4d87b3f50a26254eebd9b1b292d09061fb9))
* **portal:** keep fleet workers and jobs with their owners ([#389](https://github.com/oisin-ee/dogsled/issues/389)) ([5473e26](https://github.com/oisin-ee/dogsled/commit/5473e2620cb16e72cba8c86b323ff75cc1309f9c))
* **web:** keep Metrics and New at the top left ([#394](https://github.com/oisin-ee/dogsled/issues/394)) ([28453d3](https://github.com/oisin-ee/dogsled/commit/28453d3225b30cf55a893f550fabda2df409d6bb))

## [0.40.0](https://github.com/oisin-ee/dogsled/compare/v0.39.0...v0.40.0) (2026-11-19)


### Features

* **update:** move a running Herdr server to a newer installed Herdr ([#375](https://github.com/oisin-ee/dogsled/issues/375)) ([e69e222](https://github.com/oisin-ee/dogsled/commit/e69e222e57c6713d052da2b6bc78b9f20e97c898))
* **web:** merge Waiting on you into one agents sidebar ([#378](https://github.com/oisin-ee/dogsled/issues/378)) ([2ef9fd7](https://github.com/oisin-ee/dogsled/commit/2ef9fd7cf28322db4cf13a028d43ea379ebc2b5c))
* **web:** move Metrics and New to the top bar ([#379](https://github.com/oisin-ee/dogsled/issues/379)) ([4eb6bb7](https://github.com/oisin-ee/dogsled/commit/4eb6bb7f0c57428a4f48b78060aa5d903f145ae6))


### Bug Fixes

* **ci:** stop release checks on the first failure ([#384](https://github.com/oisin-ee/dogsled/issues/384)) ([a88a93c](https://github.com/oisin-ee/dogsled/commit/a88a93c078054b7e7accfe8062b5ff382729ed7b))
* **pi:** make plan submission available in every session ([#380](https://github.com/oisin-ee/dogsled/issues/380)) ([a6dab93](https://github.com/oisin-ee/dogsled/commit/a6dab9344722039a6098476a62cf1842c2f9716f))
* **portal:** keep interview images clear of answer controls ([#383](https://github.com/oisin-ee/dogsled/issues/383)) ([00ba87a](https://github.com/oisin-ee/dogsled/commit/00ba87aaad876f46c16d2d1c89144df5fd6f9d89))
* **portal:** open large model lists without freezing the browser ([#381](https://github.com/oisin-ee/dogsled/issues/381)) ([b3fb7e0](https://github.com/oisin-ee/dogsled/commit/b3fb7e0dc399b6542a756ecc547d01e248d423bc))
* **update:** never hand off a Herdr server whose systemd unit would kill its panes ([#377](https://github.com/oisin-ee/dogsled/issues/377)) ([5d4779f](https://github.com/oisin-ee/dogsled/commit/5d4779fea3eadd4483e0f3067135ec7ebab3014c))

## [0.39.0](https://github.com/oisin-ee/dogsled/compare/v0.38.0...v0.39.0) (2026-11-18)


### Features

* dogsled updates itself and its plugins from each release ([#371](https://github.com/oisin-ee/dogsled/issues/371)) ([bc283d0](https://github.com/oisin-ee/dogsled/commit/bc283d029f9a970f932b3e2017e7c8312bf5f3cd))
* **portal:** fleet metrics page ([fca7994](https://github.com/oisin-ee/dogsled/commit/fca7994437b7c378e34555a4646cbf44a2675a5b))
* **portal:** share a searchable model and effort picker below the composer ([#370](https://github.com/oisin-ee/dogsled/issues/370)) ([59bddc4](https://github.com/oisin-ee/dogsled/commit/59bddc4889b99fcebea6dc44ea64aa5bf8e26f0d))


### Bug Fixes

* **close:** wait for close, accept child names, and name peer refusals ([7f27553](https://github.com/oisin-ee/dogsled/commit/7f275538d32d118bae85fec01ed45e9eedbab5b4))
* **close:** wait for close, accept child names, and name peer refusals ([133920c](https://github.com/oisin-ee/dogsled/commit/133920cc7ca899b7c9804a3614d9143b5929130b))
* **sidebar:** keep resource holds out of agent cards ([bd656a9](https://github.com/oisin-ee/dogsled/commit/bd656a905cf20fdc8e0351df4f6b3bcec1c872b5))
* **sidebar:** keep resource holds out of agent cards ([fee95a4](https://github.com/oisin-ee/dogsled/commit/fee95a41615af5e6a57055bda498aed1262ba6ec))
* **watchdog:** report a job that retention closed before any scan saw it end ([#367](https://github.com/oisin-ee/dogsled/issues/367)) ([4f48cfe](https://github.com/oisin-ee/dogsled/commit/4f48cfe3a97da2b8ad46ca59709d1c08829db7a2))

## [0.38.0](https://github.com/oisin-ee/dogsled/compare/v0.37.3...v0.38.0) (2026-11-17)


### Features

* **metrics:** index transcripts and report fleet metrics ([88389c2](https://github.com/oisin-ee/dogsled/commit/88389c2e7a50726ae77c01b5566c4ee72ce048f0))
* **metrics:** index transcripts and report fleet metrics ([aed76e8](https://github.com/oisin-ee/dogsled/commit/aed76e880a4282facca07c3458a7952342aab643))
* **portal-types:** metrics plan and report wire types ([62c7222](https://github.com/oisin-ee/dogsled/commit/62c7222c19afb06c3c2d0710e60a2e8e3ebb621e))
* **portal-types:** metrics report wire types ([4d32e5e](https://github.com/oisin-ee/dogsled/commit/4d32e5e6633794202f000b3726e3928f8ab741c5))


### Bug Fixes

* **lifecycle:** bound command capture and report lead ownership ([#352](https://github.com/oisin-ee/dogsled/issues/352)) ([02eac9f](https://github.com/oisin-ee/dogsled/commit/02eac9fb54c7f32682abbd5ce29456df6af92f2d))
* **metrics:** name peer hosts by their label ([df137ce](https://github.com/oisin-ee/dogsled/commit/df137ce78461a25660d6030f333d76c708a0dfb1))
* **portal-types:** ten histogram buckets per decade ([61fb5c2](https://github.com/oisin-ee/dogsled/commit/61fb5c20aced5e78e4c8ff0c1e66de701cce98d5))
* **serve:** own Pi's interviews and plan reviews on every host ([e1a09f0](https://github.com/oisin-ee/dogsled/commit/e1a09f0460cce8578dd42fa7bad8402d7fb86bcd))
* **skill:** keep land.md to the checks the global rules require ([1e1ce05](https://github.com/oisin-ee/dogsled/commit/1e1ce05221fb057673bac4606808d1b54782d8d9))
* **skill:** keep land.md to the checks the global rules require ([02d3b75](https://github.com/oisin-ee/dogsled/commit/02d3b7524bae4c8be17844c7a4a8f7176ea5b419))
* **ssh:** retain safe response decode diagnostics ([#357](https://github.com/oisin-ee/dogsled/issues/357)) ([051e2b5](https://github.com/oisin-ee/dogsled/commit/051e2b532852e05304d76abe2065d292bfc096aa))
* **temp:** own fixture state and sweep orphaned scratch ([#350](https://github.com/oisin-ee/dogsled/issues/350)) ([de3d31c](https://github.com/oisin-ee/dogsled/commit/de3d31cd6fc0003b5c15a0b886005d32c8f823e2))

## [0.37.3](https://github.com/oisin-ee/dogsled/compare/v0.37.2...v0.37.3) (2026-11-17)


### Bug Fixes

* **ci:** run the full suite only before a release, and land changes without the heavy gate ([e1e58b4](https://github.com/oisin-ee/dogsled/commit/e1e58b4be25ff8f9fbfa4669f4976f9101d788a4))
* **ci:** run the full suite only before a release, and land changes without the heavy gate ([1c8dcd9](https://github.com/oisin-ee/dogsled/commit/1c8dcd951331eb948d0cd00c6bcd198ddc21e05f))
* **portal:** make the model picker a dropdown beside the composer ([e687acf](https://github.com/oisin-ee/dogsled/commit/e687acfe5ea1132f0eddf663f96afc2af1fd2b76))
* **serve:** answer Pi's activity and settings on every host ([8c2a54e](https://github.com/oisin-ee/dogsled/commit/8c2a54ee61aecb717d097de2e0106f363b75f9e0))

## [0.37.2](https://github.com/oisin-ee/dogsled/compare/v0.37.1...v0.37.2) (2026-11-17)


### Bug Fixes

* **portal:** live fleet view, worker lifecycle, and readable leads ([#345](https://github.com/oisin-ee/dogsled/issues/345)) ([12fdd32](https://github.com/oisin-ee/dogsled/commit/12fdd32c1d6f0cd1846df2215e0d2b889ba4b543))

## [0.37.1](https://github.com/oisin-ee/dogsled/compare/v0.37.0...v0.37.1) (2026-11-16)


### Bug Fixes

* **ci:** rebalance the macOS test shards ([6d584f4](https://github.com/oisin-ee/dogsled/commit/6d584f49aa8896b4c6f3a3edd61b1111b39240d6))
* **skill:** do the change in the lead session unless it needs parallel writers ([#340](https://github.com/oisin-ee/dogsled/issues/340)) ([1da4bd6](https://github.com/oisin-ee/dogsled/commit/1da4bd6b42300526d3b5bf984923aefd537d6c16))

## [0.37.0](https://github.com/oisin-ee/dogsled/compare/v0.36.2...v0.37.0) (2026-11-14)


### Features

* **portal:** model and thinking picker for Pi sessions and new conversations ([#338](https://github.com/oisin-ee/dogsled/issues/338)) ([75613c6](https://github.com/oisin-ee/dogsled/commit/75613c620919bb3bc8548a3a844c7cb43461c124))


### Bug Fixes

* **observation:** keep untyped Pi models and live settings sessions ([#341](https://github.com/oisin-ee/dogsled/issues/341)) ([1950f8e](https://github.com/oisin-ee/dogsled/commit/1950f8e1d30bdc9991cfef1c5d8ef3dab676f2e2))
* **portal:** remove close publication delays from retained history ([febcfb3](https://github.com/oisin-ee/dogsled/commit/febcfb35afd1119f2231379401c0429a18af23b5))
* **work:** target settlement ticket and item reads ([f58f007](https://github.com/oisin-ee/dogsled/commit/f58f007f26e03d4cbeb2df23372d4d03b6617064))

## [0.36.2](https://github.com/oisin-ee/dogsled/compare/v0.36.1...v0.36.2) (2026-11-13)


### Bug Fixes

* **close:** remove saved checkouts after their pane is gone ([#334](https://github.com/oisin-ee/dogsled/issues/334)) ([211a473](https://github.com/oisin-ee/dogsled/commit/211a473e13a47701add80bf7a12b7554150ee2f4))

## [0.36.1](https://github.com/oisin-ee/dogsled/compare/v0.36.0...v0.36.1) (2026-11-13)


### Bug Fixes

* **observation:** select domains and frame replies so no publication is too large ([3c56ef1](https://github.com/oisin-ee/dogsled/commit/3c56ef126d3acbe30364e505ecd7dd00009494e9))
* **observation:** select domains and frame replies so no publication is too large ([dbaab3f](https://github.com/oisin-ee/dogsled/commit/dbaab3f5fba3158548e9d47d528b8686ca2b5c89))

## [0.36.0](https://github.com/oisin-ee/dogsled/compare/v0.35.0...v0.36.0) (2026-11-11)


### Features

* **portal:** add session close controls ([9bd4eab](https://github.com/oisin-ee/dogsled/commit/9bd4eab5736311959e6abfa04d9b6098b0b31737))
* **portal:** add terminal session close controls ([f609a58](https://github.com/oisin-ee/dogsled/commit/f609a587482e0c875b3f9ddf67870a624da6906b))
* **portal:** integrate session close controls ([7a86706](https://github.com/oisin-ee/dogsled/commit/7a8670636349ff4f0dbefc85a9eb726932808ae1))

## [0.35.0](https://github.com/oisin-ee/dogsled/compare/v0.34.2...v0.35.0) (2026-11-11)


### Features

* **checkout:** keep a worker's repository at a standard path on peers ([b988f48](https://github.com/oisin-ee/dogsled/commit/b988f484aeb7980f6ebc249beeee573eaee5d128))
* collect agent batch with repository transfer, catalogue recovery and load-race fixes ([6cb3a7b](https://github.com/oisin-ee/dogsled/commit/6cb3a7bc9d159c4c1372b292886dda28aac5b8cd))
* **repo:** open a repository on any host ([c2fd182](https://github.com/oisin-ee/dogsled/commit/c2fd182406f63aba0ca5c892ae9c6b35f867747f))
* **service:** log per-phase observation timing once a minute ([99a1b91](https://github.com/oisin-ee/dogsled/commit/99a1b91bf836e1e61d530ed3e324926be321ec01))
* **transfer:** apply received changes to working files ([e3512cf](https://github.com/oisin-ee/dogsled/commit/e3512cf546dcbade9c7050780ee23ca459845429))
* **transfer:** capture and import a pinned source ([89e7044](https://github.com/oisin-ee/dogsled/commit/89e704465ab3cd14190616277c4c7c89a1e8ba56))
* **transfer:** capture and import a pinned source ([e30c58f](https://github.com/oisin-ee/dogsled/commit/e30c58f51e010c4796c4c51d66e57abbc0b09ebd))
* **transfer:** deliver transfers to another host ([bba9ca9](https://github.com/oisin-ee/dogsled/commit/bba9ca90b997777b91aa0175a658acf47c75629f))
* **transfer:** send, list, show, and drop transfers ([4ebd024](https://github.com/oisin-ee/dogsled/commit/4ebd024a1205a40dd0da09c9e1ca9846c101b254))


### Bug Fixes

* **activity:** bound registration refusal memory and skip invalid panes ([63bf732](https://github.com/oisin-ee/dogsled/commit/63bf732f6036139d2cf0574e63d93c559706c50c))
* **activity:** register Pi live detail when verifiable, without console output ([f443a7d](https://github.com/oisin-ee/dogsled/commit/f443a7de94011a4c9f8c38050955a6decc9a78d6))
* **activity:** verify producer registration against a post-receipt sample ([332ffe8](https://github.com/oisin-ee/dogsled/commit/332ffe86adc8c6fdbd3198742050d9e82af9383c))
* finish the activity-startup batch (header notices, test watcher leak, load-stable peer fixtures) ([67c8949](https://github.com/oisin-ee/dogsled/commit/67c89497d96e474f89b0f7c8d5668b8d22838fc0))
* **inbox:** hide requests from agents that have closed ([59b9e1e](https://github.com/oisin-ee/dogsled/commit/59b9e1eb84871ae4fe2cc1ec1559509062deacaa))
* **launch:** back off refused-job release retries and log changes only ([ff3cc69](https://github.com/oisin-ee/dogsled/commit/ff3cc69e2efc2c2f693b44b72f216d92088ba596))
* **observation:** log dropped IPC clients ([#321](https://github.com/oisin-ee/dogsled/issues/321)) ([a479b93](https://github.com/oisin-ee/dogsled/commit/a479b9337e57a3bfa38a22fad6a2dcfe01eb1d34))
* **observation:** measure one collection in the boundary test ([737a119](https://github.com/oisin-ee/dogsled/commit/737a1195e2dc471307847d227bbdb4654c56801d))
* **pi:** preserve terminal observation errors ([#320](https://github.com/oisin-ee/dogsled/issues/320)) ([a02b1f8](https://github.com/oisin-ee/dogsled/commit/a02b1f8427392062f987bda3a165d9331d21d365))
* **pi:** register live activity once the session is verifiable and stop console output ([6da106e](https://github.com/oisin-ee/dogsled/commit/6da106e42d668201c8edcfa41b70b2c5d296f2cc))
* **pi:** stop test watchers after failed assertions ([983ab8c](https://github.com/oisin-ee/dogsled/commit/983ab8c90e8e1194438e17aee967e67880acf6be))
* **portal:** publish the repository catalogue on the portal stream so the picker recovers ([01688d2](https://github.com/oisin-ee/dogsled/commit/01688d29b6d092ec22e46b5ada4a033e47de8afe))
* **shell:** let deadline cleanup reap the command leader on macOS ([560683c](https://github.com/oisin-ee/dogsled/commit/560683c640294b3d36d00bb0eaf81ed58d193265))
* **sidebar:** exit when the terminal is lost and reap test sidebars ([a31ed64](https://github.com/oisin-ee/dogsled/commit/a31ed6493dffa1120621a7e83f86a89abf36bec0))
* **sidebar:** watch the terminal on stdin, since Darwin reports POLLNVAL for /dev/tty ([6248a12](https://github.com/oisin-ee/dogsled/commit/6248a1269474fb5785ce32c9e5a05ece0def5de5))
* **todo:** fence delta sessions from older extensions and validate deltas on read ([abbdc33](https://github.com/oisin-ee/dogsled/commit/abbdc33f4c2222b7b8b34b130bf01d004478928f))
* **todo:** save task changes as deltas instead of full snapshots ([c4ed5a3](https://github.com/oisin-ee/dogsled/commit/c4ed5a34164db0624693b5164415d751527da226))
* **transfer:** record the source commit and reuse Git isolation ([2ee24e2](https://github.com/oisin-ee/dogsled/commit/2ee24e23a5912705b9c0d7616419374bf2618045))
* **wait:** report a deadline reached before the target was resolved ([b223d58](https://github.com/oisin-ee/dogsled/commit/b223d58ac5506515dc49d3948d8ee68794d3bdfa))
* **web:** drain refused request bodies so refusals are not reset ([#318](https://github.com/oisin-ee/dogsled/issues/318)) ([454b286](https://github.com/oisin-ee/dogsled/commit/454b286a18985480314eba7849e52abbada971d0))
* **web:** keep catalogue notices out of the New header ([f86bbe4](https://github.com/oisin-ee/dogsled/commit/f86bbe41e4a3d7083f3fb4716540af1a1f579867))
* **web:** keep the retained catalogue when a fetch fails without repositories ([cda0892](https://github.com/oisin-ee/dogsled/commit/cda0892eda01994a2f1b8bdd37ec6023bff8455b))


### Performance Improvements

* **activity:** read only appended transcript bytes for conversation detail ([f25aed4](https://github.com/oisin-ee/dogsled/commit/f25aed420e2b18bd62564ced5530f4623b775a44))

## [0.34.2](https://github.com/oisin-ee/dogsled/compare/v0.34.1...v0.34.2) (2026-11-09)


### Bug Fixes

* **activity:** let producers recover registration without stealing ([#317](https://github.com/oisin-ee/dogsled/issues/317)) ([66c5774](https://github.com/oisin-ee/dogsled/commit/66c577460e728713e55fdd152526c59a132f9b8c))
* **release:** reuse the PR's CI proof instead of rerunning the suite ([aab621c](https://github.com/oisin-ee/dogsled/commit/aab621c650b1c05f904b52ea48f892b475f72df5))
* **release:** reuse the PR's CI proof instead of rerunning the suite ([ce78863](https://github.com/oisin-ee/dogsled/commit/ce78863b1b97bad4d9807313d31354a02fea365c))

## [0.34.1](https://github.com/oisin-ee/dogsled/compare/v0.34.0...v0.34.1) (2026-11-09)


### Bug Fixes

* **portal:** keep resource holds out of the Workers tab ([a13b8aa](https://github.com/oisin-ee/dogsled/commit/a13b8aa4777fdeb3c3d5cacfcc307696dcb5fc71))
* **portal:** keep resource holds out of the Workers tab ([834ecbb](https://github.com/oisin-ee/dogsled/commit/834ecbbd736840092ba52757dc0a66c9dfd409b8))
* **web:** keep the local activity producer routes stable ([cbaf87d](https://github.com/oisin-ee/dogsled/commit/cbaf87d485c32e1191310e6bd94f1fb4b5687c5f))
* **web:** keep the local activity producer routes stable ([b63db6e](https://github.com/oisin-ee/dogsled/commit/b63db6e1bf2d8ef11936644b825489003dde36a8))

## [0.34.0](https://github.com/oisin-ee/dogsled/compare/v0.33.0...v0.34.0) (2026-11-08)


### Features

* **activity:** carry reasoning and tool detail on the wire ([2c85a42](https://github.com/oisin-ee/dogsled/commit/2c85a42a1ad1abd63db0e2545af01078d58bd0a6))
* **activity:** carry reasoning and tool detail on the wire ([f553fb8](https://github.com/oisin-ee/dogsled/commit/f553fb88abf0fdbaa290116b1314fe99d1448760))
* **files:** capture bounded typed Git status ([3435682](https://github.com/oisin-ee/dogsled/commit/343568258e531fa5ff99153084d68747093f0047))
* **leads:** GitHub catalogue, leads on any host, portal on every host ([83c65d7](https://github.com/oisin-ee/dogsled/commit/83c65d71396d24388cebb7ec9e1836965bcd9643))
* **leads:** start leads on the roomiest fleet host ([11f3cb2](https://github.com/oisin-ee/dogsled/commit/11f3cb27745a4d06f4b912c5cc44d56f8f0656d9))
* **portal:** address agents across fleet hosts ([ce9f63b](https://github.com/oisin-ee/dogsled/commit/ce9f63bc5732f9aba5ca8f619ecc796b515e6702))
* **portal:** move lead workers into a Workers tab ([73dea6c](https://github.com/oisin-ee/dogsled/commit/73dea6c2d4a70ac82084964c31722a5c31776c42))
* **portal:** move lead workers into a Workers tab ([c484cae](https://github.com/oisin-ee/dogsled/commit/c484cae3af6aa158b666dbafd2f7f256d1c80ac4))
* **portal:** serve files as an independent agent detail part ([3560f36](https://github.com/oisin-ee/dogsled/commit/3560f364284124558ba2f71f73c0177d3102da4d))
* **portal:** show checkout changes in a Files tab ([fac7a08](https://github.com/oisin-ee/dogsled/commit/fac7a080f40c9275c8801ebf12f2e8251b3cf232))
* **portal:** show checkout changes in Files tab ([7d0b93e](https://github.com/oisin-ee/dogsled/commit/7d0b93ece29883adc60e47671ee38215bfa019a3))
* **repos:** publish GitHub catalogue for the New picker ([28f71c0](https://github.com/oisin-ee/dogsled/commit/28f71c04a4b37097828751e3c3be9cebbf4e7ad3))
* **web:** render reasoning and tools in one conversation stream ([d55a567](https://github.com/oisin-ee/dogsled/commit/d55a5675fadc27b7ca0f899643c003a9c3ef4bfe))
* **web:** render reasoning and tools in one conversation stream ([4d1c504](https://github.com/oisin-ee/dogsled/commit/4d1c504d34501e4ce2ebf55f8754d28535624719))
* **web:** share held remote agent streams ([9fa7520](https://github.com/oisin-ee/dogsled/commit/9fa752034675ae1abed31b0f3a00b496f49486ca))


### Bug Fixes

* **agents:** publish independent detail part revisions ([f8221b2](https://github.com/oisin-ee/dogsled/commit/f8221b29327c85fd84929780bcd4348d85db95b6))
* **board:** leave hold rows without an owner host ([f84b922](https://github.com/oisin-ee/dogsled/commit/f84b9225aad753ae0b8e18103ef69d7c2d3feccf))
* **cleanup:** attribute detached agent tool processes to panes ([a6bfc95](https://github.com/oisin-ee/dogsled/commit/a6bfc9569bbacec36279ef78c623fcaefdbe456c))
* **cleanup:** attribute detached agent tool processes to panes ([7b2add5](https://github.com/oisin-ee/dogsled/commit/7b2add5e182bd7b0060cbc3b90c4131df387cc98))
* **files:** pin Git status diagnostics to the C locale ([126c728](https://github.com/oisin-ee/dogsled/commit/126c72831d602e6c0c61472569508c02047be472))
* **holds:** read validity rows and their owners together ([29f5b91](https://github.com/oisin-ee/dogsled/commit/29f5b91c1498bb33f5adcc11d128456663382bc6))
* **observation:** a missing long state path reads as serve not running ([ca8dfdf](https://github.com/oisin-ee/dogsled/commit/ca8dfdf8925234937f36b7323eb9e1b05a0fea50))
* **observation:** an unlisted pane is not found even with a captured detail ([bc12f7b](https://github.com/oisin-ee/dogsled/commit/bc12f7bc8dee0ce6a6a5519acf5eda1e89137e17))
* **observation:** deliver pane detail directly from workers ([5e28a8c](https://github.com/oisin-ee/dogsled/commit/5e28a8c72272f8d8a91f86c4691a43f4bca6d551))
* **observation:** deliver pane detail directly from workers ([8316294](https://github.com/oisin-ee/dogsled/commit/83162943c6f3e7de9bc77281ce67148e1ce85b20))
* **observation:** publish revisions only for content changes ([1b91542](https://github.com/oisin-ee/dogsled/commit/1b91542ec2394b4972b8e8c2adc5e1b119b32e04))
* **portal:** distinguish unsupported files from peer failures ([d59ce3b](https://github.com/oisin-ee/dogsled/commit/d59ce3bef8a4743667add24abad217d79f04b3a2))
* **portal:** let accordions fill their column ([16d1458](https://github.com/oisin-ee/dogsled/commit/16d14587cdef20ceb683700d10d128b6ac07aaaa))
* **portal:** refetch only changed agent view parts ([2c160b4](https://github.com/oisin-ee/dogsled/commit/2c160b4f703c8d8fead23d77df3d01d1962b0d87))
* **portal:** refuse unrelated prompts to blocked agents ([601a48f](https://github.com/oisin-ee/dogsled/commit/601a48f0e202a86ec43b05d8d6feb28a1d3323d3))
* **preservation:** hash and read snapshot files in one Git process each ([03d8d08](https://github.com/oisin-ee/dogsled/commit/03d8d08ddad7b932ffb2b113f84e131fbaf6202d))
* **preservation:** hash and read snapshot files in one Git process each ([4455067](https://github.com/oisin-ee/dogsled/commit/4455067c8ab514669abdf8f0950d9065864ca6e2))
* **release:** gate and tag only the commit the run is for ([8af7b39](https://github.com/oisin-ee/dogsled/commit/8af7b3919b2a3471e58953c96bb8409a77d96af8))
* **release:** settle every outstanding release, not only the push that merged it ([c0a85bf](https://github.com/oisin-ee/dogsled/commit/c0a85bf6c444534530a4e736c1130c14bb8e8988))
* **release:** settle every outstanding release, not only the push that merged it ([e659c8c](https://github.com/oisin-ee/dogsled/commit/e659c8c114d8169e41cd9b58b1f841ce618ea6fb))
* **sidebar:** keep observation gaps off the terminal it draws on ([f16b8a8](https://github.com/oisin-ee/dogsled/commit/f16b8a8420afa43b988cba177314ff78ca31c997))
* **web:** drop the review list's unused import ([841fee4](https://github.com/oisin-ee/dogsled/commit/841fee40da7fc98c2b930a864bc628bf5772ec27))
* **web:** keep agent view loading until its first snapshot ([1f5498e](https://github.com/oisin-ee/dogsled/commit/1f5498eca1dfe93be7492ea06d10cdb185d68a06))
* **web:** make reviews and questions follow inbox revisions ([fe23d64](https://github.com/oisin-ee/dogsled/commit/fe23d64e2867ddc661ed60712a39897fd87d4e31))
* **web:** read agent parts once and retain activity stream ([698841e](https://github.com/oisin-ee/dogsled/commit/698841ed11a8b2610bbf10f87151a571c9042922))
* **web:** refetch only changed agent view parts ([b620dcc](https://github.com/oisin-ee/dogsled/commit/b620dcc7a8e9cd7072359ccbe11bf8d6817ac4f9))

## [0.33.0](https://github.com/oisin-ee/dogsled/compare/v0.32.0...v0.33.0) (2026-11-05)


### Features

* **activity:** publish Pi events and follow session-safe live data ([a4fd315](https://github.com/oisin-ee/dogsled/commit/a4fd315635ffa6e8471a49f4f7044c1dfe212d49))
* **leads:** start, keep, and close top-level Pi leads from CLI, MCP, and portal ([8a1f2dc](https://github.com/oisin-ee/dogsled/commit/8a1f2dcfb8f08ede14a888880dc6759c71e39bb5))
* **leads:** persist ownerless records and exclude admission demand ([5f3ff63](https://github.com/oisin-ee/dogsled/commit/5f3ff63d30c81cdd1b951be552c29ab4c93b829f))
* **leads:** persist ownerless records and exclude admission demand ([9249a9f](https://github.com/oisin-ee/dogsled/commit/9249a9f96f639c6c41cf4f83cb50ddc49f34a7f3))
* **observation:** centralize session-qualified agent details ([f1fea4d](https://github.com/oisin-ee/dogsled/commit/f1fea4dd7a6b4352e16b057a542156a71b240f05))
* **observation:** centralize session-qualified agent details ([262c8cf](https://github.com/oisin-ee/dogsled/commit/262c8cf89d0acd70351fa3981f1f64ab04e51079))
* **observation:** collect local facts in serve ([fc77bc0](https://github.com/oisin-ee/dogsled/commit/fc77bc0ca7431d2ac85345c05ee4f730f10bbadc))
* **observation:** collect local facts in serve ([69d7d9e](https://github.com/oisin-ee/dogsled/commit/69d7d9e604405a7796ebdec127ef6f017e3d924e))
* **observation:** cut hooks, lanes and placement to the publication ([cf98fd1](https://github.com/oisin-ee/dogsled/commit/cf98fd14eb5d99f9d3e3422b224d365d04b0f95a))
* **observation:** exchange host-owned peer facts in serve ([d6d2612](https://github.com/oisin-ee/dogsled/commit/d6d26127f6cdfa4172313bfa470bef7ea49afcce))
* **observation:** exchange host-owned peer facts in serve ([be1e688](https://github.com/oisin-ee/dogsled/commit/be1e68819486cb2fb404de0927e884b92abdb430))
* **observation:** publish immutable revisions over a local socket ([f57f52b](https://github.com/oisin-ee/dogsled/commit/f57f52bddbcb6ec2952cbd8a745a223d68f33749))
* **observation:** publish immutable revisions over a local socket ([8bc8ef2](https://github.com/oisin-ee/dogsled/commit/8bc8ef2ff2e7281467ece0a7b3e57df6e6f8bc6f))
* **observation:** publish shared reader projections ([b9a11cf](https://github.com/oisin-ee/dogsled/commit/b9a11cfda1d8a40f61814da7995c7cc5530fb0a5))
* **observation:** publish shared reader projections ([a469f9a](https://github.com/oisin-ee/dogsled/commit/a469f9ae07300ad9beb1129d5c760f1327beb78c))
* **observation:** read CLI and MCP views from publications ([ac00db5](https://github.com/oisin-ee/dogsled/commit/ac00db573280caceca61fb527b2b6a560535ba98))
* **observation:** read CLI and MCP views from publications ([06a6ab6](https://github.com/oisin-ee/dogsled/commit/06a6ab6ff68c9f50060ebd0f3533620debb63231))
* **observation:** serve one portal revision ([a10fd76](https://github.com/oisin-ee/dogsled/commit/a10fd7636f37db7b97e6beb7295b239ae7b9e3d7))
* **observation:** wake collection from local changes ([6f2ce50](https://github.com/oisin-ee/dogsled/commit/6f2ce50c41b02337a0bb6e15149b9eb9c8b36f6e))
* **observation:** wake collection from local changes ([a6b3a98](https://github.com/oisin-ee/dogsled/commit/a6b3a983b4aa961aba67ec0ca32a69c2f5ca3077))
* **observation:** serve-owned live activity authority ([569f00b](https://github.com/oisin-ee/dogsled/commit/569f00bcdf75c5b63116420d7a79d0dd678a3c15))
* **pi:** follow one publication subscription per session ([2628488](https://github.com/oisin-ee/dogsled/commit/26284880a5280c936d3985be741c7251fb1dbeac))
* **portal:** attributed conversation history for the timeline ([36e10b6](https://github.com/oisin-ee/dogsled/commit/36e10b6b8f43da1fd216522eb031f7b87ef0f2a8))
* **portal:** render the conversation message timeline ([0d8c0e1](https://github.com/oisin-ee/dogsled/commit/0d8c0e1727daba40fe87b57c2a706c9a7e7f42be))
* **repo:** configure repository list and CLI commands ([6835289](https://github.com/oisin-ee/dogsled/commit/68352890fb043a2fee533cc8dc5a4753f99f62a8))
* **repo:** configure repository list and CLI commands ([a0a938a](https://github.com/oisin-ee/dogsled/commit/a0a938ad710a170297db2788eb18c536cb76b52d))
* **sidebar:** render subscribed publications without observation ([a3a7976](https://github.com/oisin-ee/dogsled/commit/a3a7976f72033467f580dbcff103896ebc4b1702))


### Bug Fixes

* **close:** honor the operation-specific native close budget ([1b3c185](https://github.com/oisin-ee/dogsled/commit/1b3c1853245605a2f26035f14bb4bf3986ab1bc3))
* **close:** retain step errors after the command budget expires ([a6f7251](https://github.com/oisin-ee/dogsled/commit/a6f725124d8b6316511499665e71e275f4ef8259))
* **done:** release stale signal guards on newly claimed input ([cecb563](https://github.com/oisin-ee/dogsled/commit/cecb563cf624055867893d6fa50e36f54159cfd2))
* **observation:** collect todos apart from host capture ([40ae5a1](https://github.com/oisin-ee/dogsled/commit/40ae5a1d1d75ef543435809334650aad52751092))
* **observation:** gate branch checks on fresh host facts ([2e4c8e6](https://github.com/oisin-ee/dogsled/commit/2e4c8e6959daf68006b0b760168e8f0e03b9a459))
* **observation:** prune expired reservations without rewriting live rows ([b40f905](https://github.com/oisin-ee/dogsled/commit/b40f90574c0d9580b50324d13b30288c165a1b77))
* **observation:** prune reservations without replacing committed state ([5f32616](https://github.com/oisin-ee/dogsled/commit/5f32616f09968f40830196407a16419311a6c885))
* **observation:** retry native exports after legacy fallback ([3109822](https://github.com/oisin-ee/dogsled/commit/3109822976f1f86ae2dff539369ae97385200982))
* **observation:** keep a final detail publication on macOS ([00a9763](https://github.com/oisin-ee/dogsled/commit/00a9763460fe86181ee02ebcf2f7196f6c42fab6))
* **observation:** publish an unreadable hold as a gap ([639c583](https://github.com/oisin-ee/dogsled/commit/639c58336c135f5c698f8cb52816e96d1c486cf2))
* **pi:** retry activity registration after session binding changes ([7985ad6](https://github.com/oisin-ee/dogsled/commit/7985ad6f6c260377ed99d70652c04365c33462ca))
* **quota:** only serve's quota lane collects; the CLI reads storage ([cfe8725](https://github.com/oisin-ee/dogsled/commit/cfe8725b9a75338f4dd8e6b44249384c9d9e292c))
* **service:** log gap diagnostics before publishing ([ecbb2a2](https://github.com/oisin-ee/dogsled/commit/ecbb2a223e7a1e15e5612f93d5ecd95d7600b787))
* **shell:** strip repository-local GIT_* variables at the spawn point ([514a8d1](https://github.com/oisin-ee/dogsled/commit/514a8d10e3ee5714a48fad0ae443f74db88c04f5))
* **skill:** limit worker roles to research and writer ([e193bdf](https://github.com/oisin-ee/dogsled/commit/e193bdfc6d70a4f8ba698535296f5e99ec43a745))
* **worktree:** normalize local identity before pure equality ([e630277](https://github.com/oisin-ee/dogsled/commit/e63027786909063a0d79ab6ca7a4406487c77689))
* **worktree:** normalize local identity before pure equality ([8acea38](https://github.com/oisin-ee/dogsled/commit/8acea38abe3a404480891b0cf8a553f39de18d92))

## [0.32.0](https://github.com/oisin-ee/dogsled/compare/v0.31.0...v0.32.0) (2026-11-04)


### Features

* **web:** redesign the portal as a dark agent console ([31b61ee](https://github.com/oisin-ee/dogsled/commit/31b61ee25d549fc3b97a50bfed12a5e55c65c77d))


### Bug Fixes

* **done:** remove handoff.lock ([fbdcdba](https://github.com/oisin-ee/dogsled/commit/fbdcdbaa9d8d2bdeb127a880095c30b84d9674d8))
* **done:** remove handoff.lock so the children lane never waits on a close ([201289c](https://github.com/oisin-ee/dogsled/commit/201289cf0f7a2d48b4e9bf49f9cc8161cf234e7a))
* **release:** grant release-please its documented permissions and state the commit-subject rule ([a798771](https://github.com/oisin-ee/dogsled/commit/a798771368c94cb4a13b8d334630476dedd02a74))
* **release:** select the dogsled lockfile version ([f2a406b](https://github.com/oisin-ee/dogsled/commit/f2a406b3ab1091144a4dce24c013e098805fd2d1))
* **service:** children lane imports handoffs without taking handoff.lock ([4a75fc2](https://github.com/oisin-ee/dogsled/commit/4a75fc2f25c2771b9768597dab0f9fbf318512db))
* **service:** children lane runs handoff only when its lock is free ([43da9e4](https://github.com/oisin-ee/dogsled/commit/43da9e431616a7d2140be29fa1825f73e3f183d1))
* **upgrade:** keep running services alive when a newer writer's handover fails ([#259](https://github.com/oisin-ee/dogsled/issues/259)) ([996fda2](https://github.com/oisin-ee/dogsled/commit/996fda2bedfd4533f7497e92a700f383ac1b335e))
* **upgrade:** remove the executable handover ([0512826](https://github.com/oisin-ee/dogsled/commit/0512826e054f42358aef762a7a69277fdc49b495))
* **upgrade:** remove the executable handover ([121a072](https://github.com/oisin-ee/dogsled/commit/121a072471cc841991a3fc9e731ab26d5cf0876a))
* **work:** keep a released completion time instead of failing admission ([b8bc70f](https://github.com/oisin-ee/dogsled/commit/b8bc70f1565f4f2d5d0622058268a844767ffd2e))
* **work:** keep a released completion time instead of failing admission ([d6e8040](https://github.com/oisin-ee/dogsled/commit/d6e804080856502e9933a679266498933b21a2ea))

## 0.31.0 - 2026-11-03

- Settle finished and refused jobs without permanent resource alarms. Keep released replay evidence until normal expiry, record agent-pane owners, and show actionable cleanup commands.
- Remote launch errors show the host and the typed refusal reason, including a missing execution directory, instead of reporting an SSH failure.
- Probe samples and cleanup pass history are typed `state.db` tables, `samples` and `host_report`. Dogsled no longer writes `samples.jsonl` or `sweeps.jsonl`, and no state record is a JSON file.
- Items and queued tickets change in one SQLite write transaction. The `items.lock` and `queue.lock` files are gone, so a close no longer waits on a file lock to record an item. Kernel locks remain only where they guard work outside `state.db`: panes, checkouts, peer hosts, the quota service, and the capacity publication protocol.
- A write to `state.db` that starts inside another write on the same thread fails at once. Before, it waited for itself until its deadline.
- Running commands and services switch to the newest valid recorded Dogsled executable without a manual restart. Live MCP sessions keep their connection and pending request. Missing or invalid executables no longer block a compatible store. Debug builds do not register in the default state directory without an explicit override.
- `state.db` is now schema version 4. A host with an older `state.db` starts again with an empty store. Let queued work finish before you upgrade a host. Delete the old `samples.jsonl`, `sweeps.jsonl`, `items.lock`, and `queue.lock` files after you upgrade.

## 0.30.0 - 2026-11-02

- Store launch receipts, progress, releases, seeds, and continuation receipts in typed SQLite tables.
- Web questions, reviews, attachment metadata, inboxes, outboxes, boards, sidebar preferences, and todo publications use typed SQLite tables. Pi publishes todo snapshots through the CLI. Credential files and agent-readable image artifacts stay as files.
- Store preparation claims, receipts, grants, expectations, and retirements in typed SQLite tables.
- Store jobs, request validity, cancellations, placement selections, reservations, and the validity clock in typed SQLite tables.
- Store host snapshots, handoffs, cleanup, custody, watchdog, quota, and preservation state in typed SQLite tables.
- Status and prompt context show failing service lanes on each host, including when the failure started and how often it repeated. Service errors and handoff warnings print only when they change or recover.
- Admissions move from one JSON file per request into typed tables in `state.db`: one `admissions` row per request, with child tables for job arguments, declined placements, custody acknowledgements, and reviews. Each field Dogsled reads is its own column. Peer protocol messages, such as commit inputs, receipts, and release certificates, are kept as the exact bytes exchanged, because their digests and replay depend on them.
- `dogsled unit settlements`, which every Pi session runs every 10 seconds, reads only the caller's unsettled units, through an index. Before, it read every admission file several times per call and reread the whole queue for each failed or cancelled ticket, so about 11 sessions kept about 11 cores busy.
- `state.db` is now schema version 2. A host with an older `state.db` starts again with an empty store. Admission files and older store contents are not read. Let queued work finish before you upgrade a host.
- Items and queued tickets are typed tables too, with each field in its own column.

## 0.29.3 - 2026-11-02

- `dogsled close` resumes an interrupted preservation close after completed teardown, final capture, or normalization without repeating completed effects. A matching origin request can resume a requestless close for the same launch. Other identity changes still refuse the retry. Unknown teardown outcomes and interrupted normalization still retain the checkout.
- Automatic cleanup removes only recorded checkouts and branches of closed children. Checkout identity must match the recorded Git directories and generation. Worktrees and branches that Dogsled did not create stay intact, even when clean and pushed. Explicit `dogsled prune` keeps its existing behavior.

## 0.29.2 - 2026-11-02

- The web portal builds its controls from the official Dioxus components and runs no hand-written scripts. Before, it used hand-written markup and `document::eval` scripts. Timers, conversation scrolling, image upload, and the marking of annotated passages are now Rust.
- The web portal has no style sheet of its own. Colors, fonts, and the page frame come from the Dioxus components theme, so the portal follows the system light or dark setting. Before, it used a fixed Catppuccin palette.
- The conversation is no longer a box with a fixed height. The page of the selected agent scrolls and follows the newest turn.

## 0.29.1 - 2026-10-30

- Admission works again when one committed unit cannot be queued. Before, a unit request saved without request validity, for example by an older `dogsled mcp`, made the service's recovery step fail on every tick, so no request was admitted on that host. Now the service logs that request and holds it alone.
- Remote jobs that need a checkout start again. Before, a job reservation took its hold without publishing the request's validity, so the following `host checkout` refused it as unprovable on every remote host.
- A session's board, sidebar, and banner show only the resource holds that the session owns. Before, every hold without an owner pane appeared in every session as a blocked card. `dogsled board --all` and `dogsled status` still show every hold.
- Every preparation claim must name its request. Dogsled no longer reads requestless claims or reports the `legacy_preparation` hold; status reports such a record as `unreadable`.

## 0.29.0 - 2026-10-29

- Each host keeps its items and its queue in one SQLite database, `state.db`, in its state directory. A change writes only the rows that changed, in one transaction. Before, each change rewrote all of `items.json` or `queue.json`, which stalled tickets once those files grew to several megabytes.
- The new store starts empty. It does not read `items.json`, `queue.json`, or `queue-format.json`. Open items and queued tickets from 0.28.1 are not carried over. Let queued work finish before you upgrade a host.
- Dogsled expires released terminal lifecycle records. It keeps output for 24 hours and removes terminal metadata only after 30 days. Explicit prune no longer deletes job JSON at the output deadline.
- Ordinary and agent reference releases use version 2 certificates, with an explicit variant for no binding. Version 1 release contracts are unchanged.
- Recorded ordinary handoffs stay readable after their closure.
- Cancelled requests that cannot be released no longer block the queue. Before, the service retried every one of them before each admission pass, so new work could wait for hours.
  - A cancellation with no saved preparation identity is held. Its release stays pending. `dogsled status` and the board show it as `cancellation_held`, with `dogsled retire-preparation <request-id>` as the command that releases it. The service retries it only when its admission, preparation, or retirement records change.
  - Admission runs first in each service pass. Cancellation repair runs after it, outside the admission lock, and tries at most 16 releases per pass. It saves all changed tickets in one queue write.

## 0.28.1 - 2026-10-29

- The npm packages publish again. The 0.28.0 release built its binaries and GitHub release, but its npm job stopped before it published anything, so 0.28.0 is not on npm. `actions/setup-node` started pnpm caching on its own, because `package.json` names pnpm, and proto had not installed pnpm yet.

## 0.28.0 - 2026-10-29

- `dogsled stop <id>` ends a pending job that never started and prevents `dogsled exec` from running it later.
- `@oisin-ee/pi-dogsled` includes the `todo` tool. Install it alone; do not install `@oisin-ee/pi-todo` next to it. Existing sessions keep their todo lists, because the stored entries do not change.
- `@oisin-ee/oisinpi` no longer includes pi-todo. It still loads pi-prewalk, pi-tiers, and pi-guardrails.
- Dogsled and the todo tool call each other directly. The seed-path, plan-approval, and work-display events are gone. `oisin.tasks.acquire.v1` stays for extensions outside pi-dogsled, such as pi-prewalk.
- The workspace includes pi-todo, pi-prewalk, pi-tiers, pi-guardrails, and oisinpi, with their Rust crates and shared toolchains. All packages release together with the Dogsled version.
- The Dogsled unit contract types come from todo-core. The wire JSON does not change.
- A new worktree runs the `setup` commands of its own `dogsled.toml`, from its base revision. Before, setup came from the host's main checkout, which can be out of date. A base without `dogsled.toml` runs no setup, and an invalid one fails like a failed setup command.
- Lifecycle and recovery: `docs/lifecycle.md` describes the states and recovery protocols below.
  - `dogsled status`, the board, and MCP list each held resource with its owner, the reason, and the command that releases it.
  - An owner or orphan close saves dirty and deleted work in a pinned, verified Git snapshot before it removes the checkout. A failed teardown keeps the checkout and shows the blocker. Snapshots can be inspected and restored.
  - `retire-preparation <request-id>` ends future use of one historical preparation claim. It never deletes a checkout and never settles a task.
  - Placement saves its capacity grant and result, and `place --resume <request-id>` replays a request without new capacity, setup, or pane. Cancellation is ordered under admission, and an unreachable host leaves its release pending.
  - Non-job requests carry the same validity record as jobs. A finished time cannot change once set.
  - A repository lock fences worktree removal against job startup and preparation.
  - A child event whose subject is gone is refused and logged, not sent to the owner pane.

## 0.27.0 - 2026-10-28

- `dogsled claim <item> [--revision N]` takes custody of an orphaned child on its recording host. Claims use the live caller identity and preserve the original owner. Repeated claims by the custodian are harmless.
- `dogsled accept <item> --result <id> --evidence <text>` records a review of the exact returned result after a custody claim. The original task stays open. MCP exposes both commands. Pi records successful receipts as `dogsled.custody.v1` audit entries without changes to task state.
- The lead skill's small-change case now counts edits, not lines. The lead edits directly when it can name every edit before it starts and there are at most 3; an added test counts as an edit. In past sessions, the number of edits predicted a change's tool calls far better than its line or file count.
- Check-ins do not repeat orphan notices. Status lists each item once as `orphaned (unclaimed)`, `orphaned (claimed)`, or `unknown`.

## 0.26.1 - 2026-10-28

- `dogsled drop` accepts an orphan from any session when the origin proves its owner pane is gone or its session ended, by the sweep's custody rule. Unreadable evidence keeps the owner rule.
- `dogsled drop` fetches origin before it counts the discarded commits. A stale default branch counted commits that had already landed.

## 0.26.0 - 2026-10-28

- The web portal is redesigned around agents. The left navigation lists every repository with its agents, and workers sit muted under their lead. A top-bar Inbox counts reviews, questions, owner prompts, and unseen workers. A waiting plan review, question set, or key prompt fills that agent's screen. The conversation tab shows the agent's full history as markdown. Leads show their task title. Closed rows no longer list on the board. Question forms show their images.
- The Pi `interview` tool and `submit_plan` open the portal on the new question or plan.
- `dogsled drop <item-id>`, and the MCP tool `drop`, delete a closed child's retained local and origin branch on its owner's request. The item leaves the board. A closed item whose done mark is gone gets its branch checked at most once an hour, and it leaves the board when the branch is gone.
- A job item stays open until a sample taken after its launch lacks its pane. Before, a sample taken before the pane existed closed live jobs at start, so their owners never heard the job end.
- A job refuses to run an expired request or one it cannot prove, and it runs only with a matching durable claim.
- One owner derives the agent lifecycle state. A handoff counts as done only after the native `done` proves it.
- Owner custody has a durable record. Check-ins go to the child's custodian, which is still its origin owner until claims ship.
- Check-ins no longer repeat "Orphaned children the sweep keeps". `dogsled status` lists each orphan once, as orphaned or unknown.
- A plain remote error names its typed cause. Remote preparation reports its cause in the ticket and the owner inbox, and it fetches a base that the peer's clone has not fetched.

## 0.25.3 - 2026-10-27

- `dogsled web` finds Herdr's socket through `herdr status server` when `HERDR_SOCKET_PATH` is unset, so the launchd service can list and message agents.

## 0.25.2 - 2026-10-27

- The Linux release build compiles dx from source, because the prebuilt dx needs glibc 2.39 and the release builds on Ubuntu 22.04. The 0.25.1 tag built no Linux archive and published nothing.

## 0.25.1 - 2026-10-27

- Release builds bundle the web portal from the `web` package. The 0.25.0 tag built no archives.

## 0.25.0 - 2026-10-27

- `dogsled web` serves a local portal at `127.0.0.1:7465`. The `[web] port` configuration sets another port. The portal shows the board grouped by repository, todos, Herdr agents and their conversations, and a message box. A panel answers a blocked agent with the keys its prompt allows. The Rust/WASM Dioxus page is embedded in the binary. The server accepts only loopback Host values and the portal's own Origin. Pi tools authenticate with a per-user token in `<state>/web/token`.
- The Pi extension adds an `interview` tool with pi-interview 0.13.0's parameters. The portal shows the questions and collects the answers. Plan mode starts with `/plan` or `Ctrl+Alt+P`, limits writes to markdown, and adds `submit_plan`.
- The portal shows plans with a line map and annotations: text, images, and Quote in message. It compares revisions and accepts approval or requested changes. An approval emits `dogsled:plan-approved`, which pi-todo consumes.
- When `dogsled web` is not running, the Pi tools fall back to `dogsled interview` and `dogsled review`. These commands serve the same form or review once on a random loopback port.
- Release archives include `dev.dogsled.web.plist`. `dogsled web` exits promptly on SIGTERM and SIGINT, even with open streams.

## 0.24.0 - 2026-10-26

- The lead skill lets the lead make an edit itself in three cases. The first case is a specified change under about 100 lines. The second case is when no host can start a worker. The third case is a direct user order. Before, the skill said the lead never edits code, so a lead started one writer for each 10-line edit. When every spawn failed, the lead refused the user's direct orders to make the change. Now step 0 keeps that work in the lead's session. Step 1 puts the small edits of one request into one unit.
- The lead skill sends exec agents that run under prewalk away from the lead procedure. Those agents run their assigned work in the same session and do not delegate.
- Agent, job, and queued rows carry the canonical repository of their checkout, as `host/owner/name` from the origin URL. The ssh, scp-like, and https spellings of one remote give the same identity, and the Pi unit protocol reads the same fixture. A checkout whose identity is known costs no `git` call.
- Repository tooling moved to proto and moon. This change does not affect installed hosts.

## 0.23.2 - 2026-10-22

- The cleanup sweep no longer closes a pane whose root process is a running command, such as the `dogsled sidebar` pane. Before, a pane counted as an idle shell whenever no foreground process had a different pid from the pane's shell pid. Herdr runs a plugin pane's command as the pane's own root process, so the sidebar looked like an idle shell, and the sweep closed the sidebar and every workspace that held it. Now only a shell that waits at its prompt is idle: a root process with another name, a shell that runs a command such as `sh -c "..."`, and process information that does not name the root process all keep the pane.
- The idle-shell rule accepts only a shell that waits at its prompt, and a cleanup report names the program of a running command without its arguments. Before, any argument the rule did not recognise still counted as an idle shell, so a shell that ran a script such as `zsh build.sh` looked idle. Now a shell with an unknown option, a script, a command string, or malformed arguments keeps its pane. A report names the program only, so an argument with a secret no longer reaches it.

## 0.23.1 - 2026-10-22

- Fixed queued wait reasons to retain each host's reservation refusal. Transient SSH failures during reservation, checkout, or preparation retry with backoff. Remote command failures, authentication failures, invalid requests, conflicts, and deadlines remain terminal. Before preparation retries, the selected host revalidates the same reservation ID. An expired reservation that the host refuses keeps its request queued with the refusal reason. Preparation records its intent before side effects and refuses interrupted work without completion proof. Completed preparations still replay by request ID.

- A committed unit whose worker pane closed without a final reply now settles as `stopped`, so its owner can release the unit.
- The Pi inbox reader catches messages that arrive before its directory watcher starts. Before, a message that arrived between the first claim and the watcher's start got no change event and waited for the next write. Now the reader drains the inbox once more after it arms the watcher, so that message arrives without another write.
- Handoff handles a missing local branch ref without repeated errors. Before, each tick logged `cannot resolve integration tips` for every such branch (3352 lines in 11 minutes on netcup). Now handoff resolves the branch through `refs/remotes/origin/<b>` when its local ref is gone. A branch with neither ref settles and no longer appears as work to land. A closed, settled mark no longer refreshes on every tick.

## 0.23.0 - 2026-10-22

- Opening the sidebar no longer takes the focus from the pane that opened it. Before, `dogsled board --open` and `--toggle` opened the sidebar pane without focus and then swapped it into the leftmost slot, but a Herdr swap always focuses the pane it moves, so the sidebar took the keyboard and the pane that asked for the board lost it. Now Dogsled remembers which pane had the focus before the swap and gives it the focus back over the Herdr socket. A dock that is already open, and a toggle that closes one, change no focus.
- The Hosts panel shows memory and disk as two matching meters, each with a Nerd Font icon and no text label. Before, line 2 read `mem ▰▰▰▰▰▰▱▱ 76%  disk 22% free`: two words named the values, and the disk had no meter at all, only free-space text. Now the memory icon (`nf-md-memory`, U+F035B) and the disk icon (`nf-md-harddisk`, U+F02CA) name them. The disk meter fills by the share of the disk in use and its percent is that same share, so a full bar means a full disk as it already does for memory, and both meters mean the same thing. Each meter takes the colour of its own admission threshold, so a disk low on space turns yellow and then red like memory does. A narrow pane gives up the disk percent first, and then the disk meter.
- `unit settlements` and `unit observe` read only the caller's unacknowledged units, and a refresh reads each remote host with one `unit-receipts` ssh call instead of one call per unit. Before, every Pi prompt ran about 30 sequential ssh calls to netcup for every owner's units, which flooded its sshd (MaxStartups drops, `ssh netcup: other`) and made Pi wait about 22 s at startup and on each prompt. A 0.23.0 caller needs `unit-receipts` on its peers, so upgrade netcup and momokaya-2 before the Mac. A 0.22.0 peer is logged and skipped, not read.

## 0.22.0 - 2026-10-22

- `dogsled sidebar` replaces the text side board (`board --side --watch`, removed). It is a ratatui app with three framed panels: Hosts, Agents & Jobs, and Todos. The Hosts panel shows each host’s load, `▲`/`?` marker, memory meter, and free disk, coloured by the admission thresholds, from the cached status; the same typed `HostBrief` now feeds `status --line`. Colours come from Herdr’s `[theme]`. The Herdr pane is `sidebar`.
- pi-todo protocol v3: Pi publishes `display.sections` (`in_progress`, `pending`, `completed`, `abandoned`) instead of provider-rendered lines, and no longer reads a board width. A v2 file is refused. This needs `@oisin-ee/pi-todo` 0.10.0 or newer (`@oisin-ee/oisinpi` 0.10.0). The service caches the sections in `todo-sections.json`, so a sidebar that starts before the service upgrades does not read the old `todos.json`. When the todo cache cannot be read, the sidebar still draws Hosts and Agents & Jobs and shows the error in its footer.
- A committed unit whose ticket ended `failed` or `cancelled` before any launch request was saved now settles as `not_started`, with the ticket and its error as the reason. Before, `unit observe` showed `unresolved` with no settlement for ever, so the owner's todo kept its claim and could not retry (for example after `ssh netcup: exit 255`). Refresh, `unit observe` and `unit settlements` write the event under the admission lock, and the owner receives it through the normal settlement delivery. A ticket that is still pending, or one that failed after a launch request was saved, is not settled: the worker may have started, so only host evidence can settle it. A settled unit cannot be committed again; the owner prepares a new revision.
- `dogsled legacy-continue <pane>` continues a seeded worker whose launch record has no owner host, on the origin host only. Such a record comes from a release before the owner host was stored, and `send` refuses every sender for it, so a worker that called `done` before its unit returned had no way to continue. The command accepts input only from the owner pane that runs the admission's origin Pi session now, as its transcript header shows. The original admission must be on this host and must have selected it. The admitted request, the saved launch, the host launch record, and the seeds must be equal, and the launch must be started and unreturned. The host checks all of this again under the admission, done, and launch locks, in that order, on every attempt. Replay protection belongs to the unit execution: before any input exists, the host writes a receipt in `launches/<request>.continuations.json` that names the exact done mark, and nothing removes it. Then it stores the input, records the outbox entry, accepts the receipt, and removes that mark. A retry after a stop at any step finishes once and returns the first record. A replay after a later `done` is refused and keeps the later mark, also after the inbox removed the first record after 24 hours. A prepared receipt whose mark is gone refuses, and puts no input. Nothing writes an owner host, a relaunch, a seal, a return, or a settlement. A remote worker or remote admission is refused, and `send` is unchanged.
- A seeded worker that calls `done` before its unit returns is no longer stuck. Before, the first idle sealed the mark. Then the inbox refused every message with `finished; start a new child`, and the check-in showed `finished`. But the handoff never closed the pane, because no terminal receipt existed, and `unit observe` stayed `running`. Now the worker host seals and finishes a seeded mark only after the launch has a terminal receipt. Until then, only the execution owner can continue the worker. The owner's message or task removes the mark, and the same pane, session, worktree, and branch continue. The host refuses input from other senders, and the worker's own claim, without a change to the mark or the inbox. Missing, unreadable, or mismatched launch evidence refuses input and never closes the pane. A mark that an earlier release sealed without a receipt follows the same rule. Nothing writes a seal, acknowledgement, acceptance, or settlement. The owner is its pane ID and hostname, both stored in the launch record, and the host compares the full sender before any change. A pane ID alone is not enough: the same pane ID on another host is a different agent. A launch record without an owner host refuses every sender.
- The `prune` path now treats a commit made after the plan as a skip too, as the removal recheck already did. Before, `apply_one` compared the whole planned tree, so a moved `head` on the same repository, path and branch was reported as `planned worktree identity changed` and alerted the owner. Now the entry is skipped with `refuse <id>: HEAD moved since the survey (<old> -> <new>)` and the worktree stays. A branch entry whose tip moved after the plan is skipped the same way, instead of `branch identity changed`. One `Tree` comparison serves all three checks. A changed repository, path or branch, or a tree that appears or disappears, is still a failure.
- An SSH read error now holds only a safe category, such as `ssh peer: connection refused`. Before, `Error::Ssh` carried raw remote stderr and remote error text in its `Display`, so a secret in a banner or a failing command could reach ticket errors, inbox handoffs, unit-evidence logs, and unit JSON. A remote deadline error no longer repeats the remote text either. The raw text is written only to the local file named by `DOGSLED_SSH_DEBUG_FILE` (mode 0600), and only when that variable is set. A peer's own refusals now carry a structured `code` in their JSON error (`NO_INBOX_READER`, `CLONE_FAILED`). The caller maps a known code to a fixed message, so a missing inbox reader and a failed clone still say what happened; unknown remote text shows only as `remote command failed`. The clone failure shows no git output. Older ticket and unit records are not rewritten.
- A launch into a pane whose shell is still starting no longer closes that pane or its workspace. Herdr answers `agent_pane_busy` while shell init children hold the foreground, and its own retry lasts 2 seconds; under load that is too short. Before, Dogsled took the answer as a final refusal and closed the pane, which removed a workspace that held only that pane. Now Dogsled repeats `agent start` on the same pane with a pause of 250 ms growing to 2 s, for about 20 seconds. If the pane is still busy, the launch fails with `<pane> was still not an available shell after <n>s; the pane stays open`, records `attempted=false`, writes no receipt, and the next attempt uses the same pane. Herdr still decides readiness; Dogsled does not poll process information. Other refusals are final as before.
- A cleanup close of a workspace that Herdr already closed (`workspace_not_found`) counts as closed, not as a failure. Herdr closes a workspace with its last pane. Other close errors still fail.

## 0.21.0 - 2026-10-22

- A long task launches reliably. Herdr types the launch as one terminal line of at most 1024 bytes, and the child contract alone used about 600 of them, so a task of a few hundred bytes failed with `agent_start_input_failed`. The task now always goes to `launches/<id>.task.md`, and Pi and Claude read the contract from `launches/<id>.contract.md`, so the line no longer depends on the task. The host that runs the child checks the line against its own paths before it creates a pane; the caller's paths never refuse a peer launch.
- Prune and the sweep no longer plan to remove a worktree while the host snapshot reports a shell in it idle for less than 15 minutes. Before, the worktree that `place` made held only an idle shell, so a pass could plan its removal seconds after the owner started work there, and the apply-time check then failed with `worktree identity changed` when the owner's first commit moved HEAD. Such a shell now holds the checkout until it has been idle for 15 minutes, the shell rule's age; a shell with no reported age holds nothing, as before. An explicit `close` and the identity check are unchanged.
- A cleanup recheck that finds a new commit in a planned worktree after the survey is now a skip, not a failure. Before, the pass reported `worktree identity changed` and alerted the owner, although only `head` had moved. Now the entry is skipped with `refuse <path>: HEAD moved since the survey (<old> -> <new>)`, the worktree stays, and the next survey re-plans it. A changed repository, path or branch, a different main checkout, or an empty head is still a failure. The recheck is as strict as before: a moved worktree is never removed in that pass.
- Cleanup messages reach only the agent that created the work: the owner of an open item that holds the worktree or pane, or the agent whose recorded launch started a child in the worktree. Before, every pane Dogsled did not launch was an operator and heard host-level failures, repository warnings, and unowned holds. Every pane in the same repository heard landed-dirty findings. So research agents that created nothing got cleanup messages and continued turns. The prompt-context cleanup line now counts only the caller's findings. Host-level failures and repository warnings have no creator: they stay in `dogsled status` and `status --brief`.
- `dogsled board --open` now docks the board in the leftmost slot of the tab, 38 cells wide, beside Herdr’s own sidebar. Before, it split the owner pane 50/50 on the right. It splits the tab’s top-left pane, swaps the new pane into that slot, and sets the split ratio over the Herdr socket. It never re-creates other panes. A new `toggle` plugin action (`dogsled board --toggle`) closes this tab’s live board or opens it. A Herdr failure is an error, with no fallback to the old split. `--open` and `--toggle` now need `HERDR_SOCKET_PATH`.

## 0.20.0 - 2026-10-21

- The Herdr plugin installs the checksum-verified release binary for its own version at `bin/dogsled` during install, building from source only when no archive exists, and its board pane runs that binary directly. Before, a shell wrapper ran whichever `dogsled` was on the Herdr server's `PATH`; an older binary rejected `--side` and the pane closed at once with no message. The shell wrappers are gone.
- Dropping a worktree registration matches the registered path and Git's path after both resolve symlinks. On macOS, a registration under `/var` now matches Git's `/private/var` path, so cleanup no longer keeps a stale registration after it reconciles a vanished worktree.
- A cleanup pass no longer fails with `cannot check worktree <path>: fatal: cannot change to <path>` when another actor removes a worktree after the pass lists it, but before the dirty check that runs `git status` inside it. This applies to the survey and to the apply-time recheck. After a Git error there, cleanup lists the worktrees again. When Git no longer lists the worktree and its path is absent, the survey plans a registration drop, and the recheck drops the registration and reports the worktree as already removed. Cleanup does not match Git's error text. A worktree whose directory remains after Git lost it is still refused. Any other Git error in an existing checkout still fails.
- A cleanup recheck that refuses an entry because its state changed after the plan is a skip, not a failure. Live work can make a planned worktree dirty or held, or a pane busy, before the removal. The entry stays, and the pass and prune list it as `skipped:` with the same `refuse` reason. `Applied` has a new `skipped` list, and the stop gate and the status failure count ignore it. Identity changes, missing entries, command errors, and unreadable evidence still fail. The recheck is as strict as before.
- An explicit `dogsled close` of a pane in a shared checkout closes only that pane. Before, when the other agents in the checkout were idle, it closed their panes and removed the checkout without warning; only automatic close kept a shared checkout. The checkout now goes with the last pane that uses it.
- A launch without a final receipt no longer holds its preparation once its recorded terminal is gone from its pane, or another terminal replaced it. Start and recovery refuse such a pane, so the launch can never use its checkout. A launch whose request lock is held, whose matching agent still runs, or that has no saved terminal identity still holds. No launch record is rewritten.
- A cleanup pass no longer fails with `worktree identity disappeared` when another actor removes a planned worktree after the survey. When Git no longer lists the worktree and its path is absent, the pass drops the registration and reports it as already removed. A path that Git no longer lists but that still exists is still refused.
- Cleanup no longer runs `git worktree remove` on a worktree whose directory remains after Git lost it: Git does not list it (for example after `git worktree prune`), calls it prunable, or its `.git` file is gone. Before, a pass could unlock it and fail with a raw Git error such as `validation failed` or `is not a working tree`; after a prune, the survey ignored it without a word and kept its registration. Now prune and the sweep report it as an `unlinked` hold, for example `worktree unregistered by git; directory remains: <path>`, with the owner's action. Status, stderr, and the stop gate show it; the gate speaks once per set. `close` refuses it before it closes or unlocks anything. Dogsled never deletes the directory. After the owner moves or deletes it, the next pass drops the registration.
- Loss checks refuse a path without its own worktree identity (its own `.git` and a matching Git top-level path) before they read status. Before, a worktree whose `.git` file was gone inherited the main checkout's untracked files as its own dirt and showed as landed-dirty.
- Cleanup failures and `unlinked` holds go to the affected item’s live owner. Unowned ones and host-level repository warnings go only to operator panes, never unrelated children.
- MCP `spawn` returns a durable ticket before agent startup. The admission service confirms startup outside the MCP call budget. CLI agent launches keep their synchronous result.
- Startup errors include recent pane output in caller or ticket errors and launch progress records. Native refusals, unknown outcomes, and recovery safeguards remain unchanged.

## 0.19.0 - 2026-10-21

- `dogsled quota` reports every enabled CLIProxy credential that CLIProxy marks `supports_quota`, other than Claude and Codex, through CLIProxy's `quota/fetch` route. Each bucket is a row with the lowercased provider as its pool. A failed fetch gives an error row for that account. Snapshot version 1 and the Claude and Codex rows are unchanged.
- Quota no longer discovers MiniMax through `claude-api-key` or parses `token_plan/remains`. A MiniMax CLIProxy plugin appears on the board without a dogsled change.
- Settled preparations no longer hold landed checkouts. A preparation that fails releases its own hold. Cleanup and close ignore a hold whose launch has a final receipt, or whose local preparation failed. A legacy hold without a request id ends when any launch of its checkout is final. Interrupted preparations, launches without a final receipt, and seeded unit refusals that their peer has not settled still hold. No state file is rewritten.

## 0.18.1 - 2026-10-21

- Prune and automatic cleanup remove remembered repository and worktree registrations only when their paths are absent. Removal rechecks absence under the registry locks and deletes no checkout data. Doctor lists the removable records without changing them. Configured paths, discovered paths, unreadable paths, and dangling symlinks remain report-only.

## 0.18.0 - 2026-10-21

- `dogsled status` now says `unreachable: <category>` for a peer that SSH cannot read, with its last snapshot age. The category is one of timeout, connection refused, host not resolved, authentication failed, remote command failed, unexpected output, deadline reached, or other. Status never shows raw SSH or remote error text, which can hold secrets. `service: down` stays only for a host that answers while its service is not running. A sleeping peer no longer looks like a stopped service.
- Agent items now retain the child host's launch-confirmation timestamp. Reconciliation ignores absent-pane snapshots from before confirmation, including late remote admissions and clock skew. Legacy items and job completion keep their existing rules.
- `done` is a durable terminal handoff. It checks worktree safety before acceptance, survives restored terminals, and rejects messages after the final turn. The child host closes its pane and agent worktree while retaining its branch. Closed branches stay on the owner’s TO LAND board until integrated or deleted. The close path shares cleanup’s linked-workspace group hold.
- Herdr now hosts a right-side Dogsled board with cached quota age, stale marking, work rows, and pi-todo’s unchanged rendered lines. Pi reuses each tab’s split and keeps the existing widget only without reachable Herdr. A pane Dogsled launched never opens a board: it keeps the widget, and its todo lines appear on the parent's board. `/dogsled` remains available in both modes.
- Launch records with obsolete terminal identities no longer hold restored panes. Empty shells use the existing 15-minute cleanup rule. Started receipts, active panes, and locked recovery checks remain protected; launch evidence stays unchanged.
- Cleanup keeps idle primary workspaces while linked workspaces remain open and explains the group hold. It also keeps their idle panes because closing the last pane can close the group. Each survey reads Herdr workspace provenance once; closure rechecks preserve the same safeguard.

## 0.17.0 - 2026-10-21

- A profile's `prompt` can be a list of files. Each one is appended to the system prompt in order, so team profiles share a common prompt and add their own.
- `dogsled quota` collects Claude, Codex, and MiniMax quota on a configured Mac through a Keychain-only management key. Versioned snapshots refresh every five minutes, persist atomically, and reach enabled peers over SSH. Cached reads never contact the provider. Account errors exclude credentials and response bodies.
- Pi runs the stop gate on every completed stop. Before, it skipped stops that ended on the assistant's message, which is every normal stop in Pi 1.3, so Pi agents never requested a cleanup pass or heard gate reminders.
- Worktree removal uses the existing 10-minute setup limit instead of the 30-second routine limit, including cleanup after failed setup.
- Pure tracked deletions lose nothing when the default branch or refreshed remote refs hold HEAD. Cleanup restores only those deleted paths before unforced removal. Other dirt still prevents removal. Board facts use the same loss rule.
- Squash detection compares the branch's net paths and before/after objects. Merges from main and reverted edits no longer block exact squash proofs.
- A tip also counts as landed through an integrated local or remote-tracking ref that contains it. The result names that ref.
- Prune and sweep use one idle-pane rule. Unfocused shells without Dogsled records close after 15 minutes at an empty prompt. Caller panes and agents without `done` stay open.
- Final launches release their verified empty panes and checkout holds. Prepared-pane refusals close their own idle terminal. Recovery retains launch receipts and checks ownership under both launch locks.
- Service status uses the service lock instead of snapshot age. Status shows age separately, and finished children can close despite late snapshots. Admission and freshness-sensitive readers retain the 30-second limit. Older peers retain age-based liveness during upgrades.
- Tick observations deduplicate shared checkouts and bound parallel checkout and shell-pane reads by available CPUs. Dirty checks and automatic-close guards remain unchanged.

## 0.16.4 - 2026-10-20

- Explicit close can retire the verified idle shell of an interrupted launch without deleting its checkout or inventing a task outcome. Unknown launch evidence and preparation holds remain intact for normal cleanup.
- Agent starts and interrupted-launch recovery share a pane lock. Recovery rejects competing ownership, changed terminals, agents, and incomplete foreground evidence. Automatic cleanup retains its existing safeguards.

## 0.16.3 - 2026-10-20

- Proven native launch refusals now settle managed executions as `not_started`, without accepting their tasks. Evidence must match the saved launch, seed, execution, and commitment; unknown outcomes remain unresolved.
- Preparations track their request owner. Refusal recovery releases only the matching hold; legacy holds without ownership evidence remain protected.
- Invalid evidence is reported per request without blocking unrelated settlements or maintenance. Local storage failures remain fatal.

## 0.16.2 - 2026-10-20

- Managed workers use deterministic 32-character agent names derived from their full task and execution references. UUID-shaped task identifiers now fit Herdr’s native name limit. Full binding checks remain unchanged; name collisions still produce a final refusal.
- Previously committed launch names are not migrated or replayed automatically.

## 0.16.1 - 2026-10-20

- Agent launches use Herdr’s native shell-readiness handling. Dogsled no longer rejects a newly opened shell while its initialization commands run. Terminal identity, foreign-agent checks, and unknown-outcome protection remain enforced.
- After a final launch refusal, Dogsled closes only an allocated pane that still has the expected terminal and a positively verified idle shell. Occupied, replaced, uninspectable, and caller-provided panes stay open.

## 0.16.0 - 2026-10-20

Repository work opens with its repository. Pi gains the structured task handoff bridge.

- Jobs and readers use their worktree’s workspace, then the main checkout’s workspace, or a new repository workspace. Remote launches follow the same rule. Branch agents still use their worktree workspace.
- The Pi bridge prepares and claims a task from pi-todo in one spawn call. It validates worker imports before a model request and delivers sealed results separately from inbox messages. Lead acceptance remains explicit.
- Runtime recovery reconciles uncommitted preparations after reload and lost prepare responses. Unknown outcomes retain their claims; recovery does not redispatch work.
- Dogsled alone registers `--todo-unit-file` and exposes the versioned seed-source capability. A compatible pi-todo provider consumes it and owns import validation.
- The Pi extension now requires Pi SDK/TUI 1.3 or later within major version 1, and Node 22.19 or later.
- Cross-repository tests load both real extensions in both orders. Executor transport is simulated in those tests; live deployment verification is separate.
- The cleanup-wakeup test uses a valid short socket path. Deadline-test failures now include the command output.

## 0.15.0 - 2026-10-20

A child finishes when it says so, not when it goes idle. A refused launch no longer holds its worktree.

- Herdr's `idle` and `done` only mean "ready for input". The sweep closed children that asked a question, orchestrators that waited for their own children, and fresh children after their first turn.
- A child calls the new `done` MCP tool, or `dogsled done`, in the turn that completes its task. The sweep closes it only after that turn ends, and only when the loss rule allows. Orphans follow the same rule.
- `done` is refused while the caller owns open items or queued tickets. A later turn, or an inbox record delivered to the child, ends the mark.
- Dogsled tells each child this contract at launch: Pi and Claude through `--append-system-prompt`, Codex through `-c developer_instructions`.
- A turn that ends without `done` still sends its reply to the owner's inbox, and says that the child waits for input.
- Breaking: an idle agent that has not called `done` holds its checkout in prune, the sweep, and an automatic close. The board shows it as running, not TO LAND. Only an explicit `dogsled close` takes it.
- Queue order holds per host. A full host no longer holds back a ticket pinned to another host with room. Before, the first ticket that found no room ended the admission pass for every host.
- A host with a stale snapshot gives the snapshot's age in its reason, such as `service: down (last snapshot 44s ago)`. The `service` field is still `down`.
- Herdr can refuse `agent start` before it types into the pane, for example with `agent_pane_busy` or `agent_name_taken`. Dogsled now treats that refusal as final. It records the refusal as the launch result, closes the empty pane it created, and does not retry. Before, the retry reported "startup outcome is unknown", and the unfinished receipt held the worktree forever.
- An unfinished launch holds its checkout only while its pane exists. A receipt whose pane is gone no longer blocks `close`, prune, or the sweep.
- Groundwork, not yet usable: the `dogsled unit` commands and the unit forms of the `spawn` tool implement the unit request protocol in `docs/unit-requests.md`. They need the Dogsled Pi bridge, which is not released. Without it, a unit spawn returns `PROVIDER_UNAVAILABLE`.

## 0.14.0 - 2026-10-20

Cleanup uses one loss rule, and the Stop gate starts each cleanup pass.

- One rule decides if removal loses work. It applies to worktrees, detached HEADs, branches, `close`, orphan close, and board facts. The checkout must be clean, and the default branch or freshly fetched remote refs must hold every commit. Ignored files do not count.
- Each pass runs `git fetch --all --prune` first. If the fetch fails, the repository gets a warning, and only the default branch counts.
- Branches with a deleted upstream get no special rule. They go when the loss rule permits removal.
- Prune and the sweep share one list of holds: active panes or processes, the caller, an unreadable process table, open agent items, pending preparations and launches, and foreign locks. An idle shell, an idle agent's own processes, or a workspace alone no longer holds a checkout. The "untouched for a day" rule is removed.
- A missing or unreadable repository is a warning. The survey continues. Before, one missing repository stopped doctor, prune, and every sweep.
- An unheld dirty checkout whose work is in the default branch is a `landed_dirty` finding, with up to ten dirty paths.
- The 10-second sweep in `serve` is removed. The Stop hook writes `sweep-request.json` and wakes the service through `sweep.sock`. The service runs one pass for each request. A socket failure is a warning, and the request file stays the source of truth.
- Each pass is recorded in `sweep.json` and in `sweeps.jsonl`, which keeps seven days. `status` shows the latest pass. The gate reports failures, repository warnings, and landed-dirty findings once for each distinct set. Successful removals give no reminder.
- Breaking: `close` refuses local-only work, also for an explicit owner close.

## 0.13.1 - 2026-10-19

- Agent admission retries retain the selected host, prepared workspace, and original terminal identity. They do not prepare the branch again.
- Interrupted starts reconcile a matching agent or a saved success receipt. Unknown outcomes fail without sending the task again.
- Replaced terminals and foreign agents are refused. Interrupted jobs remain inspection-required instead of being restarted.
- Existing partial placements are preserved and are not adopted automatically.

## 0.13.0 - 2026-10-19

wrangle is now dogsled. The old name was too close to Cloudflare's wrangler. Nothing reads the old names, so update every host at once.

- The binary, crate, and repository are `dogsled` (`oisin-ee/dogsled`). The Pi package is `@oisin-ee/pi-dogsled`.
- The Claude and Codex plugin is `dogsled@dogsled`, the Herdr plugin is `dogsled`, and the MCP server is `dogsled` (`mcp__dogsled__*`).
- The environment variables are `DOGSLED_CONFIG`, `DOGSLED_STATE`, and `DOGSLED_BIN`. A repository's worktree file is `dogsled.toml`.
- Configuration and state live in `~/.config/dogsled` and `~/.local/state/dogsled`. Move the old directories while the service is stopped. The service units are `dev.dogsled.plist` and `dogsled.service`.

## 0.12.3 - 2026-10-19

- The Pi work widget uses the wrangle board design again: a header with counts and a load meter for each host, then the current task, then agents, jobs, and queued work grouped TO LAND, ATTENTION, RUNNING, and WAITING with aligned harness·model, host, activity, and age columns. This replaces the compact WORK strip from 0.12.1.
- Alt+W and `/work` still expand the widget in place. The expanded widget keeps the board's header, groups, and columns, and adds a view line, a selection marker, and key hints.
- The Todos view hosts the provider-owned pi-todo view inline.

## 0.12.2 - 2026-10-18

- The compact Pi widget shows the current task and named agents and jobs above the editor.
- Alt+W and `/work` expand or collapse the same widget. Work details stay inline. The editor draft stays unchanged.
- Modified shortcuts navigate work and run explicit actions without taking ordinary typing from the editor.
- Pre-commit checks select Rust and Pi verification from staged paths. Changes to shared check configuration still run both gates.

## 0.12.1 - 2026-10-18

The 0.12.0 release was cancelled before publication to synchronize the Cargo lockfile.
The shared work UI ships in 0.12.1.

- Pi shows one WORK strip for branch-backed todos and owner-pane agents and jobs. Compatible pi-todo providers retain standalone display when the shared presenter is absent.
- `/work` opens a bounded keyboard-operated overlay. Inspect read-only todos, agent output, and retained job tails; confirm job stops and queued cancellations, or send inbox messages. `/wrangle` retains administration.
- Job guidance uses non-blocking Wrangle commands instead of background-task tools. Execution and completion delivery retain their existing owners.

## 0.11.0 - 2026-10-18

Nothing types into an agent's terminal any more.

- `wrangle hook inbox --harness claude|codex --event Stop|UserPromptSubmit` reads the inbox for Claude Code and Codex. The plugin registers it on both events. At `Stop` records continue the turn (`decision: block`); at `UserPromptSubmit` they are `additionalContext` beside the user's text. An idle Claude or Codex agent sees a record at its next prompt or stop.
- Watchdog check-ins are `check-in` inbox records, not `herdr agent prompt`. An owner without an inbox reader gets none until it has one. A finished child's reply comes only from the sweep; its check-in is no longer immediate. `watchdog.json` drops `deliveries`.
- Admission notices go only through the inbox, to working owners too.
- The Pi extension is published to npm as `@oisin-ee/pi-wrangle` with each release, after the binaries; `pi install npm:@oisin-ee/pi-wrangle@<version>`. The package holds only `pi/` and the skill. At session start it warns when `wrangle --version` differs from its own version.

## 0.10.0 - 2026-10-18

Wrangle replaces Shepherdr for delegation: one board, one inbox, and children that close on events.

- `wrangle agent --kind pi|claude|codex` passes the task as a launch argument, or as `launches/<id>.task.md` when it has a newline, a leading `-` or `@`, or more than 4000 characters. `--message-file` reads it from a file or stdin. Nothing is typed into the new pane. A failed `herdr agent start` is retried with backoff, three tries in all, then the owner's inbox reports the failure.
- `--profile NAME` (Pi) reads `~/.config/wrangle/profiles/NAME/profile.json` on the child's host and passes `--model`, `--thinking`, `--append-system-prompt`, and `pi_args`. Shepherdr profiles load unchanged. `wrangle profiles` lists them.
- The inbox: `wrangle send TARGET [--host H] --message|--message-file`, `inbox claim|ack|list|path`. Records live per Herdr terminal on the target's host; a claim is a lease, offered again with backoff until acknowledged. A target without a reader fails at once and the sender hears so. The service gains an inbox lane.
- Event-driven close: when a child's turn completes and it is idle or done, the sweep captures its final reply, puts it in the owner's inbox, and closes a clean reader or a writer whose branch has landed. A writer with commits waits under TO LAND; blocked and working children never close; nothing closes on a timer. A blocked child sends one `blocked` record per episode.
- `wrangle board [--owner|--all] [--json]`: an owner's children, jobs, and tickets grouped TO LAND, ATTENTION, RUNNING, and WAITING, with harness, model, and activity. The prompt context's close commands become one `To land:` line.
- `wrangle read TARGET`: a child's or job's newest output and its captured reply.
- `wrangle mcp` serves `status`, `spawn`, `run`, `send`, `inbox`, `read`, `close`, `stop`, `cancel`, and `place` as MCP tools over stdio. The Pi extension, the Claude plugin (`.mcp.json`), and the Codex plugin (`codex-mcp.json`) register it. No tool waits.
- One backoff (10 s, doubling with jitter, 5 min cap) for inbox leases, follow-up, peer reads, and launch retries. Host reports gain `retry_ms`; `wrangle retry HOST` reads a host again now.
- `wrangle machine list|rename|enable|disable|reconnect|add` manages Herdr's saved machines; `reconnect` and `add` open a tab for SSH prompts.
- Pi: a board widget replaces the items widget; `/wrangle` opens a control panel (Status, Hosts, Profiles, Inbox); the extension reads its inbox, injects records as `wrangle` messages (steer while running, a new turn when idle), and acknowledges them once Pi has saved them. `@earendil-works/pi-tui` is a peer dependency.
- Breaking: the Pi extension no longer tracks or places Shepherdr `agents spawn` calls, and `pi/placement.ts` is gone. Use `wrangle agent` or the `spawn` tool.
- `close` removes only agent worktrees (locked `agent:worktree`). A child in any other checkout, such as its owner's, loses only its pane. Before, closing such a child removed the owner's worktree.
- Probe agents gain `terminal_id`, `completion_seq`, `cwd`, the session's model and activity, and worktree facts (branch, ahead, dirty, landed). Items gain `harness`, `profile`, `model`, `role`, and `reply`; old `items.json` still loads.

## 0.9.1 - 2026-10-16

- Admission counts every active agent (live and not `idle`) as declared demand for as long as it runs, not only for its 90 s reservation. A host now needs `cores − reservation_load × (active agents + reservations)` of at least `free_core_fraction_min × cores`, and total memory of at least `memory_reserve_bytes × (active agents + reservations + 1)`, as well as the measured CPU and free-memory rules. Headroom is the smaller of the measured and declared free cores. An agent waiting on its model used almost no CPU, so a host with many agents looked free between builds; netcup admitted 13 agents in 32 minutes and ran at busy p90 0.95. The refusal reason now names the active count.
- `place`, `run`, and `agent` queue a new request when a ticket is already pending, so the service admits tickets in order. Before, a new request could take a host slot ahead of waiting tickets.

## 0.9.0 - 2026-10-15

- `serve` sweeps on its own action worker, beside the watchdog and admission. Each pass builds the doctor plan in sweep scope and applies only entries whose removal loses nothing: ended job tabs and shells in deleted directories (and a workspace made only of them), clean integrated worktrees and clean detached worktrees whose HEAD is on a remote when no pane, workspace, or process holds them, and local branches with no worktree whose every commit is on a remote ref. It uses the same checks as `close` and `prune`, never touches the service's own pane, workspace, or directory, logs each removal as a `wrangle sweep:` line on stderr, and continues past a failed entry. Doctor and `prune` behave as before; everything else stays for `prune`.
- The sweep closes an orphaned child as `wrangle close` would when its owner pane no longer exists, its agent is idle or done, and its worktree is clean with every commit on a remote ref. A remote child closes with the new `host close --pushed`. A dirty, unpushed, working, or blocked orphan stays open. Current status lists each item once as `orphaned (unclaimed)`, `orphaned (claimed)`, or `unknown`. Check-ins no longer repeat orphan notices. Status JSON gains `orphans`.
- Doctor reports a `targets` class: build output, a directory with a `CACHEDIR.TAG` cache-directory signature directly under a main checkout or linked worktree, such as Rust's `target/`. It is removable when no workspace shows the checkout and no pane or process works in it; only `prune targets` removes it, after it checks the tag again.
- Doctor also reports a branch as integrated when a clean `git merge-tree` result equals the default branch's tree. The detail names the merge-tree rule. Conflicts and changed trees do not satisfy this rule. Integration checks disable external diff tools and text conversion. The merge-tree check uses an isolated object store without user configuration or attributes.
- Close each job tab after `exec` saves the final record and reports completion. `wait` and `logs` still work after the tab closes.
- Log pane-close failures to stderr without changing the job result. Prune retains its ended-job-tab fallback.
- Create and remove worktrees natively, without `wt` or host `mise` tasks. An optional `wrangle.toml` in the repository's main checkout sets `[worktree]` `dir` (default `.worktrees`), `setup`, and `teardown`. Commands run with `sh -c` in the worktree and can use `{main}`, `{path}`, and `{branch}`, each quoted as one shell word. Unknown placeholders and unknown keys are errors. A missing file means the defaults.
- `place`, `agent --branch`, and `run --branch` run `git worktree add` (a new branch from `--base` or the default branch, or an existing branch), lock the worktree with the reason `agent:worktree`, run `setup`, and open it with `herdr worktree open --no-focus`. A failed `setup` removes the new worktree and the branch it made, and placement fails. When the main checkout had no Herdr workspace, wrangle records the anchor in `.git/agent-worktree-anchor`. Refusals match the old `agent:worktree` task: an invalid branch name, `--base` for an existing branch, a foreign lock, and a workspace that already shows the worktree.
- `close` and `prune` run `teardown` in the worktree first, so a failure keeps the worktree, its panes, and its lock. Then they close its panes and workspace, unlock, and run `git worktree remove` without force. The branch is deleted only when the integration check finds it integrated, so a squash-merged branch now goes too. After the last child, the anchor workspace closes when it is unfocused, is not the caller's, and has one pane with no agent.
- `close` also refuses a worktree outside the repository's worktree directory and a caller whose directory is inside the worktree. The JSON `worktree` result gains `anchor_closed` when the anchor closed.
- Doctor lists detached-HEAD worktrees. One is removable when it is clean, no pane holds it, and a remote branch holds its HEAD. `close` refuses a detached worktree and points at `prune`.
- Breaking: remove `hooks.prepare` and `hooks.remove` from the host config. A `[hooks]` table is now an unknown-key error. Move repository remove hooks, such as `.config/wt.toml` `[pre-remove]`, to `wrangle.toml` `teardown`.

## 0.8.2 - 2026-10-15

- Prune closes an ended job's tab at once when its shell is at an empty prompt. The job log keeps the output. A shell in a directory that no longer exists also closes at once. Other idle shells still need a day.

## 0.8.1 - 2026-10-15

- Doctor's process scan tolerates panes that close after the pane list. All process queries share the same closed-pane handling.

## 0.8.0 - 2026-10-15

- Doctor no longer lists a new worktree as merged when its base moves on. A worktree whose HEAD has not moved since Git made it, on a branch with no commits beyond the base, holds no work: it is ordinary work for its first day, then removable. Before, its branch counted as merged as soon as it was an ancestor of the base, so a worktree an agent had just made was removable.
- Doctor and prune no longer stop when a pane closes between `herdr pane list` and `herdr pane process-info`. A closed pane runs nothing.
- Admit on free cores and free memory instead of the one-minute load average. Free cores are `cores × (1 − busy) − reservation_load × reservations`, busy being the CPU busy fraction over the last probe interval (`/proc/stat` deltas on Linux, `iostat` on macOS). A host needs `free_core_fraction_min × cores` free (default 0.25), `memory_reserve_bytes` free per reservation plus one (default 3 GiB), and macOS memory pressure below critical. On the measured fleet the load rule refused the Mac while it was free 84% of the time; the research note in `docs/research/2026-10-15-admission-metric.md` records the evidence. Config keys `load_per_core_max` is gone; `free_core_fraction_min` and `memory_reserve_bytes` replace it (unknown keys are still errors).
- Probe `busy`, `cpu_ticks`, and `memory.pressure_level`; status lines show busy cores over cores. With a finite cgroup limit the probe reports whichever of the cgroup and `/proc/meminfo` has less free memory.
- Append every probe to `~/.local/state/wrangle/samples.jsonl` (seven-day window) so thresholds can be re-scored on real data.

## 0.7.3 - 2026-10-15

- Find a stacked branch as integrated when each branch in the stack landed as its own squash. A branch whose commits split into consecutive runs, each applied by one commit on the default branch, is integrated; doctor names every applying commit.
- Doctor finds more cruft. New classes: `branches` (local branches without a worktree, removable when integrated or fully on a remote), `workspaces` (a workspace whose every pane is idle closes whole), and `repositories` (a configured path that is not a checkout).
- Doctor finds a shell pane idle for 24 hours. The service records when each shell last had no foreground command, because Herdr reports no activity time.
- Doctor removes a worktree with no commits a day after Git made it, and reports unused worktrees with unmerged work: commits ahead, commits on no remote, and the last commit's age.
- Doctor reads repositories from Herdr workspaces and the new `[cleanup] repositories` policy, so repositories without a live pane are checked.
- The integration search merges each path on its own and reads each commit's changes from one `git log`. On a host with 250 branches, doctor took 13 seconds instead of 7 minutes.

## 0.7.2 - 2026-10-14

- Let prune try every entry. A failed or refused entry no longer stops the rest; prune reports each failure and exits with status 2. `--json` returns `{results,failures}`.
- Drop a worktree's registration when `close` removes it, so doctor no longer lists it as a stale registration.
- Show the last lines of a failed remove hook's output, not only the task runner's summary line.

## 0.7.1 - 2026-10-14

- Never list a repository's main checkout as a cleanup candidate, even when it lags the remote default branch. List each linked worktree once when the repository is registered through a symlink.

## 0.7.0 - 2026-10-14

- Skill: spawn a placed agent with `placement=pane pane=<pane_id>`. Without `placement`, Shepherdr ignored the prepared pane and opened a tab in the caller's workspace.
- Pi: give every `agents spawn` without a `placement` its own worktree workspace. Use the prepared or open worktree pane, or place a new `agent/<label>` branch with `wrangle place`. A queued or failed placement blocks the spawn with its reason.
- Find integrated worktrees from Git alone: a deleted branch, an ancestor of the remote default branch, or a branch that one commit there applies (merge, squash, or cherry-pick). A branch on the base tip is not a candidate.
- Do not count a shell with no foreground command as holding a worktree. Prune closes such panes and the worktree's workspace before removal. Doctor reports held integrated worktrees with the reason.
- Add `hooks.remove` (`{branch}`, `{path}`), default `mise run -q agent:worktree-remove -- {branch}`. `close` and `prune` both remove through it; wrangle no longer runs `wt` or `git worktree remove` itself.
- Let `close` finish a child tab in the caller's own workspace. Refuse only the caller's own pane, a worktree the caller works in or shows, and busy panes in the worktree.
- Print the full `wrangle close PANE --host LABEL` command for each finished child in `status`, prompt context, and check-ins.
- Let prune drop a stale registration whose worktree directory is gone. Run remote `doctor` and `prune` under the setup time limit.

## 0.6.2 - 2026-10-14

- Accept a host checkout whose origin names the same repository in another spelling, such as `git@github.com:owner/repo.git` for `https://github.com/owner/repo.git`. Compare host and repository path, not the raw URL.

## 0.6.1 - 2026-10-14

- Remove the hourly automatic worktree cleanup from `serve`. Wrangle never removes anything on a timer.
- Prompt the owner as soon as its child finishes, with the exact `wrangle close` command. Idle and done count as one event.
- List close commands in prompt context only for the caller's own finished children. `status --brief` shows only the count.
- Stop prompting about an agent item after it closes.

## 0.6.0 - 2026-10-14

- Add `close PANE [--host H]`: close a finished child's Herdr workspace, remove its worktree with `wt remove` so the repository's remove hooks run, and end its item. Refuse active agents, dirty or foreign-locked worktrees, and the caller's own workspace before any change.
- Keep an idle or done agent item open until its pane closes. Check-ins name the exact `wrangle close` command, and the brief, status, and Pi widget show unclosed children.

## 0.5.0 - 2026-10-13

- Detect transcript stalls, publish stall timestamps, and set or clear sidebar marks. Include stall counts in prompt context.
- Add durable idle-owner check-ins, job-completion events, and top-level stall notifications, independent from admission and publication.
- Resolve exact Claude and Codex transcript session IDs without choosing an ambiguous file.
- Add read-only `doctor`, confirmed `prune`, and hourly safe worktree cleanup in registered repositories.
- Revalidate complete Git identities and remove only the approved path. Keep repository registrations after the last worktree removal.
- Preserve cleanup reports when registered paths are missing or unreadable. Never kill reported processes or force-remove worktrees.
- Stop observing closed items. Show sanitized transcript activity rather than agent footer lines in check-ins.

- Package wrangle hooks and one shared skill for Pi, Claude Code, and Codex. Add Claude and Codex marketplaces.
- Add `hook context --harness claude|codex|pi`, with event-specific JSON or plain text from the shared brief formatter.
- Bound prompt context to five seconds. Missing Herdr, snapshots, or binaries do not block prompts.
- Keep package versions aligned with Cargo and verify plugin paths and release service templates in tests.

- Keep job capture and exit status independent from a closed pane output.
- Enforce one command deadline across discovery, preparation, transport, and lock waits. Bound routine operations to 30 seconds and setup operations to 10 minutes.
- Run service actions independently from snapshot publication and record ticket timeouts without stopping the probe loop.
- Keep the Pi polling timer active after an initial refresh failure. Race concurrent store tests through barriers.

- Add jobs (`run`, `exec`, `ps`, `logs`, `stop`, `wait`) with output logs, process-group cancellation, deadlines, and sidebar lifecycle reports.
- Add harness-independent `agent`, owner-host `track` and `items`, and locked FIFO admission with `cancel` and idle-owner wake-ups.
- Add jobs to host snapshots and open items and tickets to status. Service admission and owner reconciliation use the peer cache.
- Clone missing repository checkouts from the caller's origin before prepare or launch. Reject origin conflicts without overwriting paths.
- Check mise trust after fresh clones and trust only the new checkout when mise refuses its configuration.
- Track Shepherdr spawns in Pi and show open jobs and tickets above the editor, refreshed every ten seconds and after tool results.
- Add `serve` with local-only probes, atomic `host.json`, memory used/total, and a configurable ten-second interval.
- Record each agent pane, harness, state, transcript path, and transcript file modification time in the host snapshot.
- Make `status` read snapshots, with parallel peer reads and a shared ten-second cache. Show stale and unavailable hosts instead of hiding them.
- Add `status --line`, `status --brief`, and `place`. Placement reserves capacity until its TTL (90 seconds by default) and can prepare a worktree.
- Run host-policy prepare hooks in the repository checkout. Restore `--base` and literal `{branch}`/`{base}` substitution. Reject unknown placeholders. Remove repository hook overrides.
- Report Linux working-set memory from the cgroup with the smallest finite ancestor limit.
- Bundle launchd and systemd service definitions in release archives. Dotfiles installs them later.
- Replace the Pi spawn tool with CLI placement and keep prompt context from `wrangle status --brief`.
- Remove leads, marks, the old spawn/ticket API, lifecycle reports, and Herdr release hooks. The new stores do not migrate old ticket state.
- Remove the sidebar snippet and obsolete lead/placement plan. Keep the Herdr status-board popup.
- Document the approved transcript-based stalls, owner check-ins, and cleanup decisions for later units.

This entry does not change package versions or publish a release.

## 0.4.0 - 2026-10-09

- Repository config: an optional `wrangle.toml` at the root of a repository sets
  `[hooks] prepare` for spawns from that repository. It replaces the host policy's hook. The lead
  reads it from the main checkout. Admission thresholds stay in `~/.config/wrangle/config.toml`.
- The `prepare` hook's `{repo}` is now valid on the admitted host. A directory resolves to its
  main checkout, so a lead inside a linked worktree works. On a remote host the checkout is
  relative to home, where ssh starts the hook. Hooks no longer need to rebuild the path from a
  fixed folder such as `~/dev/<name>`.

## 0.3.0 - 2026-10-09

- Lifecycle log: the ledger appends `queued`, `admitted`, `spawned`, `released`, and `cancelled`
  events to `events.jsonl` under its lock. It stores no prompts or messages, keeps 30 days, and
  skips a torn line instead of failing.
- New command `wrangle report [--since <duration>] [--json]`: per-ticket queue wait and run time,
  plus host refusal counts with reasons.
- `wrangle status` shows the refusal reason for every ineligible host.
- The Pi tool passes `base` only to the `prepare` hook, never to Shepherdr's spawn.

## 0.2.1 - 2026-10-09

- The Pi tool never blocks: every spawn goes to `agents spawn` with `blocking: false`, so the call
  returns once the child has its task and the lead keeps working. The child's completion arrives
  as a Shepherdr message. The `blocking` parameter is removed.

## 0.2.0 - 2026-10-08

- One lead per repository. The first spawn from a Herdr pane claims the lead for the pane's
  repository (`⌂ <repo>`, tokens `role=lead`, `repo=`). A second live lead is refused with
  `lead_exists` before anything is admitted; `take_over=true` / `--take-over` moves it.
  New command `wrangle lead`.
- Children carry `lead=lead:<repo>` instead of `owner=`. `wrangle status` lists every lead with
  its children before the hosts; older `owner=` children are grouped too.
- Layout is no longer a choice: the Pi tool drops `placement`, `workspace`, and `pane`, and the
  CLI drops `--workspace`. A child with a branch opens in its worktree; any other child opens as
  a tab in the lead's workspace (a new workspace on a remote host). `spawn --lead` is optional
  inside Herdr.
- Pi widget shows the session's lead, its children by status, the queue, and host headroom;
  refreshes on every call and every 60 s while work runs. Toasts on spawn and on `lead_exists`.
- `wrangle status --sidebar` prints the Herdr sidebar rows (`herdr-sidebar.toml`).

## 0.1.1 - 2026-10-08

- Herdr plugin: `pane.closed` and `pane.exited` release the pane's reservation; a `board`
  popup runs `wrangle status --watch`.

## 0.1.0 - 2026-10-08

- Skill `wrangle`: the orchestration procedure for Pi and for shell harnesses.
- README: install, configuration, CLI, Pi tool, sidebar rows, skill.

- Pi tool `wrangle`: `spawn` (default) admits on the host with the most headroom, runs the
  `prepare` hook when `branch` is set, calls Shepherdr `agents spawn` on that host, and marks
  the child pane; `status`, `cancel`, `help`. Queued calls return a ticket at once.
- Queue: tickets persist in the session (`wrangle-queue` entry), a poll timer (30 s → 60 s)
  re-admits the oldest ticket, admission sends a `wrangle` wake-up message, `wrangle ticket=…`
  reuses the stored arguments; queued tickets show in a widget above the editor, as a
  `queue` token on the lead's Herdr pane, and as a toast.
- CLI `spawn` for harnesses that are not Pi (Claude Code, Codex, …): admit or resume a ticket,
  place a pane (the `prepare` hook with `--branch`, else a new tab or workspace), `herdr agent
  start`, mark, `herdr agent prompt`. An agent blocked on a startup dialog keeps its pane and
  returns `status: blocked` with the next step.
- Engine: `prepare` command runs the policy's `[hooks] prepare` template on a host.
- Engine: `probe`, `admit`, `release`, `status`, `cancel`, `mark`, `queue`, `notify`, and the
  per-host `host` primitives. Balanced admission by headroom, TTL reservations under a
  per-host lock, queue tickets, remote hosts over `ssh -T` (`remote_command`, default
  `mise x -- wrangle`).
- Scaffold: Cargo crate, Pi package manifest, CI, cargo-dist release workflow.
