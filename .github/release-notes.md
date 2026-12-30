**New in 0.3.7**

A calmer reading pane, and your inbox in GitWorkflow.

Mail:

- **The open mail comes first.** The bar with everything from a company is
  gone, and so are the parts of a conversation from other folders. Only
  mails of the same conversation in the open list stay, as folded cards.
- **Other conversations with a contact.** One quiet line above the mail. It
  searches when you click it and opens as a menu, so the mail stays where
  it is.

GitWorkflow:

- **Your inbox in GitWorkflow.** GitWorkflow 1.4.23 can show your
  conversations and make jobs of them. It cannot send, move or delete
  anything; a mail you pick up gets the category GitWorkflow. Off until you
  switch it on in Settings > AI, per account.
- **To GitWorkflow.** A button above a mail sends the conversation there as
  a proposal.

Updated: minor Rust dependencies.

**From 0.3.6**

Drafts that Claude Code or another AI app prepares for you now keep their
formatting.

Mail:

- **Lists and bold text in AI drafts.** Bullets, numbered lists, nested
  items and bold text arrive as real formatting, in BE-Mail and in Outlook.
  Numbering can carry on after a heading. New mails and replies both work.
- **Nothing hidden in a draft.** Links, images and HTML from an AI app stay
  plain text, so what you see in the draft is what you send.

Updated: minor Rust dependencies.

**From 0.3.5**

An AI assistant that reads new mail along with you and writes drafts in
your own style, and access to your mail for apps like Claude Code. Nothing
is ever sent without your click.

Mail:

- **AI assistant.** With your own Claude API key, a strip above an open
  mail shows what it asks of you, a short summary and a suggested task.
  A badge in the list marks mail that needs a reply or an action, and a
  filter shows only the mail you still have to answer.
- **Drafts in your style.** The assistant learns from your sent mail how
  you write to each contact and prepares a reply for senders you know.
  Make it shorter, friendlier or more formal with one click, or give your
  own notes per person, per company or for all your mail.
- **No more duplicate drafts on IMAP accounts.** Every automatic save left
  another copy in your drafts folder. Now there is one, and it is gone
  once you send the mail.
- **Closing keeps your last words.** Text you typed while a draft was
  being saved could get lost when you closed the window right after.

Tasks:

- **Fill in with AI.** When you make a task from a mail, Claude can fill in
  the title, description and date for you.

Settings:

- **New AI tab.** Working in the background is off until you switch it on,
  per account and with a monthly budget. Mail from addresses and domains on
  the exclusion list never goes to the AI. Office 365 accounts only.
- **Access for AI apps (MCP).** Let Claude Code or another AI app search
  and read your mail, look up addresses and prepare drafts while BE-Mail
  is open. It cannot send, delete or move anything. Off by default; the
  AI tab shows how to connect. Office 365 accounts only.

Updated: Tauri 2.13.1, lettre and serde_json (security fixes) and other
minor dependencies.

**From 0.3.4**

Cards on the task board are coloured by their date instead of by hand.

Tasks:

- **No more card colours.** The coloured band above a card is gone, and
  so is the colour picker in the card. A card now only gets a project;
  columns and projects keep their colours.
- **Today in orange, overdue in red.** A card whose follow-up date is
  today gets an orange edge and date, a card past its date a red one.
  The Tasks for today list uses the same colours.

Updated: Tauri 2.13 and other minor dependencies.

**From 0.3.3**

The task board fits more columns and lets you file new cards straight
into a project.

Tasks:

- **Six columns side by side.** Columns get narrower as you add more, so
  six always fit without scrolling. From the seventh column on, a
  scrollbar appears below the board.
- **Scroll with the mouse wheel held down.** Hold the mouse wheel down
  and move the mouse left or right to scroll a wide board sideways.
- **Pick the project first.** Add card now starts with a project picker,
  with the title below it. On a project board that project is already
  selected.
- **Cards take the project colour.** A new card, also one made from a
  mail, gets the colour of its project. Change it in the card to set
  your own; moving a card to another project only changes a colour you
  did not pick yourself.
- **Dates on the right.** The follow-up date on a card always sits at
  the right edge, and long project names end neatly instead of being
  cut off.

Updated: a minor Rust dependency.

**From 0.3.2**

Tasks remind you when they are due, and finished cards move to an archive.

Tasks:

- **Due cards stand out.** A card whose follow-up date has come gets a
  red edge on the board, and a notice in the top right corner says how
  many tasks need action today.
- **Tasks for today.** Click the notice, or the red Today button above
  the board, for a list of overdue and today's cards. Give each one a new
  follow-up date with the same field as in the card (pick a date, Today,
  Tomorrow or Next week) or finish it in one click.
- **An archive for finished cards.** Cards that have been in a column
  that counts as done for 2 days leave the board and go to Archive at the
  bottom left. Archive in an open card puts a card there right away.
- **Put back or delete for good.** In the archive you can put a card back
  on the board, delete it, or empty the whole archive at once. Deleted
  cards and their attachments are really gone from the task database.
- **Add column at the top.** Add column is now a button next to the
  filter and opens the column dialog with name, colour and Counts as
  done.

Updated: a few minor Rust and npm dependencies.

**From 0.3.1**

Tasks replace assignments: a board per project, right next to your mail.

Tasks:

- **A board per project.** Cards sit in columns you set up yourself, such
  as To do, In progress, Waiting for client and Done, each with its own
  name and colour. Drag cards between columns, within a column or onto
  another project; drag a column header to change the order.
- **Everything on the card.** A card holds a description, colour,
  follow-up date, a link to the mail it came from and attachments. Paste
  a screenshot with Ctrl+V or drop files on an open card; the first image
  shows on the card itself.
- **Tasks from mail.** Make task (or t) on an open message creates a card
  that links back to that mail, with the project suggested from the
  sender's domain.
- **Follow-ups at a glance.** The red number on the Tasks button counts
  the cards whose follow-up date has come.
- **Assignments are gone.** The Assignments module and its button above
  a message have been removed. Your old assignments data stays on disk
  untouched.

Mail:

- **Tidier folder list.** Folder rows in the sidebar are more compact,
  and the expand arrow no longer touches the edge of the highlight.

Updated: Tauri 2.12.7 and DOMPurify 3.5.0 (cleans the HTML of incoming
mail).

**From 0.3.0**

Mail now keeps a conversation together, wherever its parts are filed.

Mail:

- **Whole conversations.** Opening a message shows the full exchange,
  including your own replies from Sent Items and older parts from
  Archive, each labelled with its folder.
- **Everything with a customer.** A bar above the message lists recent
  conversations with the sender's company, so a reply on the wrong mail
  is one click away. It marks the ones awaiting your reply.
- **One toolbar row.** All message buttons sit side by side in one row
  across the top of the window.
- **Deleted elsewhere.** A message deleted in another mail app now leaves
  the list with a clear notice instead of an error.

Calendar:

- **Meeting details in the invitation.** Time, place, your response and
  a small view of your own calendar that day, clashes included. A moved
  meeting shows the old time struck through, and the header says when
  someone sent it on behalf of a colleague.

Everywhere:

- **Safer.** A mail can no longer lay a fake screen over the app, links
  in mail only open web pages, external images never reach your local
  network, and calendar setup no longer sends your mail password to a
  website.
- **Faster.** Connections to Office 365 and IMAP servers are reused
  instead of rebuilt for every click.

Updated: Tauri 2.12.6, DOMPurify 3.4.18 (cleans the HTML of incoming mail)
and the IMAP library 3.0 (preview).

**From 0.2.0**

- **New update channel.** Updates now come from this repository. Coming
  from 0.1.x? Install this version once by hand.
- **Security updates** for SQLite, TLS and the bundled libraries.
