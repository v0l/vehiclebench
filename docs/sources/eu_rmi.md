# EU repair and maintenance information (RMI) portals

Checked on 26 Nov 2026. Only public landing pages were opened. No account was made, nothing was bought, no program was downloaded or run. Prices and export formats behind a login are therefore unchecked, not guessed.

Pages used:

- L1: Regulation (EU) 2018/858, Articles 61 and 63, read on the UK legislation site (the retained text, https://www.legislation.gov.uk/eur/2018/858/article/61 and `/article/63`). The EUR-Lex copy answers with an empty body to automated readers, so the EU text itself was not opened. The UK copy has UK edits, marked in the text (they replace EU bodies with UK ones). Article 63 and 61 wording on access and fees is the same in the EU act as far as the ACEA summary (A1) says, but that was not compared line by line.
- A1: ACEA RMI summary, https://www.acea.auto/fact/repair-and-maintenance-information-rmi/, and the ACEA list "RMI Service Information", https://www.acea.auto/fact/rmi-service-information/ (the list of maker links, read and opened one by one).
- Each maker landing page named in the table, opened with an ordinary HTTP GET on 26 Nov 2026.

I did not find a public list from an independent operator association (FIGIEFA, FIA Region I, AFCAR). figiefa.eu and fiaregion1.com answer, but I did not find an RMI list on them. The ACEA list is the maker side list.

## What the regulation says (L1)

- Article 61(1): makers give independent operators unrestricted, standardised and non discriminatory access to vehicle OBD information, diagnostic and other equipment and tools including the complete references, available software downloads, and repair and maintenance information. The wording asks for machine readable and electronically processable datasets and access to the remote diagnosis services dealers use, plus a standard secure remote facility for security system operations.
- Article 61(2): information goes on the maker's website in a standardised format, and for independent operators who are not repairers also in a machine readable format. Detail is in Annex X, which was not read.
- Article 61(5): training material too.
- Article 61(7) and (8): makers of parts, diagnostic tools and test equipment, and makers of alternative fuel equipment, get the OBD and RMI information on a non discriminatory basis. This is the clause an independent tool maker such as us could use. It says "interested manufacturer ... of diagnostic tools". Whether our project qualifies is a legal question, not answered here.
- Article 61(9): repair and maintenance records held in a central maker database are free for independent repairers.
- Article 63(1): makers may charge reasonable and proportionate fees, which must not discourage access, taking account of how much the operator uses it. Free for approval and market surveillance authorities and technical services.
- Article 63(2): access must be offered by the hour, day, month and year, with fees that vary with the period. Makers may also offer per transaction access. An independent repairer picks time based or transaction based when both exist.

Consequence: a person can buy access by the hour or day, but the regulation does not make the information free, does not make it downloadable as a data set for redistribution, and does not give us a right to copy it into a product. Portal terms of use decide that. No portal terms were read here, so "no" below means we do not copy anything.

## Portals

Use column values as in `docs/sources.md`. `no` rows say why. Status is `read` for a landing page that was opened, `listed` where only the ACEA list names it. Price shows only what a public page stated.

| Maker | Portal (from A1) | Public page said | Cost | What a user can export | Status | Use |
|---|---|---|---|---|---|---|
| BMW, Mini | https://aos.bmwgroup.com/ | JavaScript page titled Aftersales Online System, nothing readable without scripts | unchecked | unchecked | read (landing page only) | no, login portal, content not seen |
| Mercedes cars and vans | https://b2bconnect.mercedes-benz.com/ | not opened by the tool (script page) | unchecked | unchecked | listed | no, login portal |
| Mercedes trucks | https://service-info.mercedes-benz-trucks.com/ | not opened | unchecked | unchecked | listed | no |
| VW, Audi, Seat, Skoda, Bentley, VW commercial vehicles | ERWIN sites `erwin.volkswagen.de`, `erwin.audi.com`, `erwin.seat.com`, `erwin.skoda-auto.cz`, `erwin.bentleymotors.com` | did not answer from this host | unchecked | unchecked | listed | no, login portal, content not seen |
| Lamborghini | https://serviceinformation.lamborghini.com/ | not opened | unchecked | unchecked | listed | no |
| Porsche | https://pcss-tsi.porsche.com/ | JavaScript landing page, nothing readable | unchecked | unchecked | read (landing page only) | no |
| Ford | http://www.fordserviceinfo.com | redirects (302), target not read | unchecked | unchecked | listed | no |
| Honda | https://www.techinfo.honda-eu.com/ (MaRIS Pay and Go) | Login, register for a new account, separate car and motorcycle sections. The name says pay and go | unchecked | unchecked | read (landing page) | no, account and payment needed |
| Hyundai, Kia | https://service.hyundai-motor.com/ | page redirects to a script, nothing readable | unchecked | unchecked | read (landing page only) | no |
| Toyota | https://www.toyota-tech.eu/ (TechDoc New Generation) | script page only | unchecked | unchecked | read (landing page only) | no |
| Lexus | https://www.lexus-tech.eu/ | not opened | unchecked | unchecked | listed | no |
| Nissan | https://eu.nissan.biz/ | single sign on form, B2B login before any content | unchecked | unchecked | read (landing page only) | no, login wall |
| Renault, Dacia | https://newdialogys.renault.com | script page titled New Dialogys | unchecked | unchecked. ddt4all's `ecu.zip` is from dealer software and is not offered here | read (landing page only) | no |
| Stellantis (Peugeot, Citroen, DS, Opel, Fiat, Alfa Romeo, Jeep, Chrysler, Lancia, Leapmotor) | https://stellantisiop.com/ (Independent Operator Portal), https://www.technicalinformation.fiat.com/, https://public.servicebox-parts.com/ | Register and login. The Fiat page lists sections for diagnosis tools, diagnosis specifications, spare part price lists, owner manuals, flat rate manual, wiTECH and a purchase subscriptions page. The Servicebox page says it is for professionals and mentions diagnosis related information, repair methods and a section for independent repairers | subscriptions, no price on the public pages | unchecked | read (landing pages) | no, account and subscription |
| Jaguar, Land Rover | https://topix.jaguar.jlrext.com/ (TOPIx) | Independent operators register and buy subscriptions for workshop manuals, electrical diagrams, technical bulletins and diagnostic release notes. Owner handbooks are free on separate Jaguar and Land Rover owner sites | subscription, price not on the page | viewing in the portal, export format unchecked | read (landing page) | no for data. Owner handbooks are free to read but not licensed for copying |
| Ferrari | https://techinfo.ferrari.com/ | did not answer from this host | unchecked | unchecked | listed | no |
| DAF trucks | https://www.daf.com/service-information (redirects to https://rmi.daf.com/en) | Register, login, payment for RMI access. Subscriptions per hour, day, week, month or year, paid by VISA or MasterCard from an EU state. Sections list a DAVIE4 diagnostic tool with its own ordering, account and payment steps | no price on the page | unchecked, the page does not say | read (landing page and the answer of a summary model, not opened further) | no, payment and login |
| Iveco | https://techinformation.iveco.com/ | not opened | unchecked | unchecked | listed | no |
| MAN trucks | https://www.asp.mantruckandbus.com/ | not opened | unchecked | unchecked | listed | no |
| Scania | https://rmi.scania.com/ | Pages for RMI portal, technical information shop, specific RMI, diagnostics, information package and technical support | shop, price not on the page | unchecked | read (landing page) | no |
| Renault Trucks | https://www.renault-trucks-independentoperator.net/ | not opened | unchecked | unchecked | listed | no |
| Cross maker | https://www.independentoperator.eu/ | The page that answered is a whistleblowing and compliance notice, not an RMI index | none | none | read (landing page) | no |

Reasons shared by the `no` rows: access needs a registered account, and fees are due for most content (Article 63). Terms of use were not read, so no portal is cleared for copying. None of the pages said a user can export a DTC list or wiring in a licensed, reusable data format.

## What it means for us

- The regulation gives a user, and maybe a diagnostic tool maker under Article 61(7), a path to buy official information per maker. That is the legal route for a user to get dealer grade data. It is not a source we can ship.
- `import` stays the use for anything a user downloads from these portals: the user holds the account and the licence, we only parse files they supply.
- Not found here and worth a person's time: the Annex X text (formats), the terms of use of two or three portals, and a price for one day of access at Stellantis, JLR or DAF.
