"""The scripted model for the lab."""
import json


def reply(messages):
    return json.dumps({"done": True, "summary": "Done."})
