const fs = require("node:fs");
const path = require("node:path");

const taskManager = path.dirname(require.resolve("expo-task-manager/package.json"));
const source = path.join(taskManager, "android/src/main/java/expo/modules/taskManager/TaskManagerUtils.java");
const contents = fs.readFileSync(source, "utf8");
const before = ".setPersisted(true)";
// Expo adds exact location fixes to this job's extras. Keep those extras in memory.
const after = '.setPersisted(!"sagapps-background-measurement".equals(extras.getString("taskName")))';
if (!contents.includes(after)) {
  if (contents.split(before).length !== 2 || !contents.includes('extras.putString("taskName", task.getName());')) {
    throw new Error("Review Expo TaskManager's Android job persistence before building Sagapps.");
  }
  fs.writeFileSync(source, contents.replace(before, after));
}
