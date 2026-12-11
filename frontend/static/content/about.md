# TendaBike

Know how long your parts last and when to maintain them.

## General use

TendaBike fetches all your activities and bikes from your activity provider. You can create parts and attach them to your bikes. You can move parts between bikes. TendaBike will calculate the use for any part you create. You can also add service plans and record services and you will get reminded if a service plan is due.

When initially connecting TendaBike to your provider it will pull all bikes and activities into the database. Don't be afraid. You can correct anything later. Changes on your provider will be replicated into TendaBike. After connecting you can start adding service plans, parts and services. This is easiest done from the bike's detail page.

## Elevation data

Some providers only track elevation gain, not loss. This is unfortunate if you use lifts or shuttles. Brakes are wearing off way faster downhill than uphill while e.g. chains wear on the uphill. If you are using a recent Garmin device and Garmin Connect, we have you covered!

This is what you can do:

1. Stop recording in lifts and shuttles. By that your provider should not track the elevation gain for the shuttle
2. Download the list of activities from the Garmin Connect website with German language settings. The resulting file will include the elevation loss
3. Import the file in TendaBike: open the user menu (top right), then **Sync** → **With CSV File**

The import runs in your browser: the file is parsed as soon as you pick it, and a preview shows what will change — every column mapped onto an activity field, every row matched to a ride by its start time. Drop or skip the rows you do not want to touch, re-point a row that matched the wrong ride, and commit: the elevation loss — and whatever else the export carries — lands on your rides in one go.
