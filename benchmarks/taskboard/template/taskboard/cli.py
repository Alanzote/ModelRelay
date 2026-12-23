import argparse
import sys
from pathlib import Path
from typing import List, Optional

from taskboard.models import Task
from taskboard.store import TaskStore


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="taskboard", description="Local task & dependency tracker")
    parser.add_argument("--store", default="tasks.json", help="Path to JSON store file")
    sub = parser.add_subparsers(dest="command", required=True)

    p_add = sub.add_parser("add", help="Add a new task")
    p_add.add_argument("id")
    p_add.add_argument("title")
    p_add.add_argument("--priority", default="medium")
    p_add.add_argument("--tag", action="append", default=[])
    p_add.add_argument("--dep", action="append", default=[])

    p_list = sub.add_parser("list", help="List tasks")
    p_list.add_argument("--status", default=None)

    p_done = sub.add_parser("done", help="Mark a task done")
    p_done.add_argument("id")

    return parser


def main(argv: Optional[List[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    store = TaskStore(Path(args.store))

    if args.command == "add":
        task = Task.from_dict(
            {
                "id": args.id,
                "title": args.title,
                "priority": args.priority,
                "tags": args.tag,
                "depends_on": args.dep,
            }
        )
        store.add(task)
        print(f"added {task.id}")
        return 0

    if args.command == "list":
        tasks = store.load()
        if args.status:
            tasks = [t for t in tasks if t.status == args.status]
        for t in tasks:
            print(f"{t.id}\t{t.status}\t{t.priority}\t{t.title}")
        return 0

    if args.command == "done":
        store.set_status(args.id, "done")
        print(f"done {args.id}")
        return 0

    return 2


if __name__ == "__main__":
    sys.exit(main())
