# herdr-pr-watch

Fills herdr's sidebar with each session's PR, CI, deploy queue state and Terraform claims. Herdr itself knows nothing
about GitHub: this script writes pane metadata tokens, and `[ui.sidebar.agents]` in `config.toml`
decides how they look. The script's docstring lists the tokens and how a session's PR is found.

```bash
contrib/pr-watch/herdr-pr-watch --dry-run   # print what it would set
contrib/pr-watch/herdr-pr-watch             # set it once
```

Set `HERDR_PR_WATCH_REPO` to the repo a bare PR number belongs to (`owner/repo`), and optionally
`DEPLOY_QUEUE_URL` to a deploy queue's `/api/queue` address for the `stage` and `tf` tokens.

To run it every 15 seconds (one run costs 1 point of GitHub's 5000/hour GraphQL budget, however many
PRs are open, so that's about 5% of it):

```bash
cp contrib/pr-watch/herdr-pr-watch.plist ~/Library/LaunchAgents/
# edit the paths and HERDR_PR_WATCH_REPO in it, then:
launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/herdr-pr-watch.plist
```

To stop it:

```bash
launchctl bootout "gui/$(id -u)/herdr-pr-watch"
```

It needs `gh`, and a CircleCI token in `CIRCLE_TOKEN` or `~/.circleci/cli.yml` to link the CI status.
When the deploy queue can't be reached, the `stage` and `tf` tokens keep their last values. Its cursor
into each transcript and its pipeline cache live in `~/.cache/herdr-pr-watch/state.json`, and
deleting that file only costs one full rescan.

Tests: `python3 contrib/pr-watch/test_herdr_pr_watch.py`
